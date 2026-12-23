//! The bar over the page: find and replace, the address of a link, or the
//! word count.

use ed_editor::rich::{Counts, FindOptions};
use ed_ui::names::Named;
use ed_ui::prompt::Prompt;
use ed_ui::theme::{self, rgb};
use gpui::{
    AppContext, Context, Div, ElementId, Entity, Focusable, KeyBinding, MouseButton, SharedString,
    Stateful, Subscription, Window, actions, div, prelude::*, px,
};

use super::DocumentView;

actions!(word_bar, [BarEnter, BarBack, BarClose, BarSwitch]);

pub fn key_bindings() -> Vec<KeyBinding> {
    // More telling than the box's own Enter.
    let c = Some("WordBar > Prompt");
    vec![
        KeyBinding::new("enter", BarEnter, c),
        KeyBinding::new("shift-enter", BarBack, c),
        KeyBinding::new("f3", BarEnter, c),
        KeyBinding::new("shift-f3", BarBack, c),
        KeyBinding::new("tab", BarSwitch, c),
        KeyBinding::new("shift-tab", BarSwitch, c),
        KeyBinding::new("escape", BarClose, c),
        KeyBinding::new("ctrl-f", super::commands::Find, c),
        KeyBinding::new("ctrl-h", super::commands::Replace, c),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKind {
    Find,
    Replace,
    Link,
    Count,
    /// The number a list starts with.
    StartAt,
    /// The number of the section's first page.
    PagesFrom,
    NewStyle,
    RenameStyle,
}

pub(super) struct Bar {
    kind: BarKind,
    /// The text to find, or the text of the link.
    first: Entity<Prompt>,
    /// The new text, or the address.
    second: Entity<Prompt>,
    counts: Counts,
    /// There was a link when the bar was opened.
    linked: bool,
    note: String,
    _watch: Subscription,
}

/// A small text button.
pub(super) fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .named(label.clone())
        .px_2()
        .py_0p5()
        .rounded_sm()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(if on { theme::PRESSED } else { theme::SURFACE }))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::HOVER)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(label)
}

/// 12345 as "12,345".
pub(super) fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

/// A list's first number, in digits of either script.
fn number(text: &str) -> Option<u32> {
    let digit = |c: char| match c {
        '\u{966}'..='\u{96f}' => char::from_digit(c as u32 - 0x966, 10),
        c => Some(c),
    };
    let digits: String = text.trim().chars().filter_map(digit).collect();
    // The most that Word takes.
    digits.parse().ok().filter(|n| *n <= 32767)
}

impl DocumentView {
    /// Opens the bar, or turns the open one into this kind.
    pub(super) fn open_bar(&mut self, kind: BarKind, window: &mut Window, cx: &mut Context<Self>) {
        let finds = matches!(kind, BarKind::Find | BarKind::Replace);
        let looked_for = self.finding.0.clone();
        let Some(e) = self.word_mut() else { return };
        let (hints, texts, linked) = match kind {
            BarKind::Link => {
                let Some(link) = e.link_state() else { return };
                let linked = !link.address.is_empty();
                let hints = ["Text to show", "Web or e-mail address"];
                (hints, [link.text, link.address], linked)
            }
            BarKind::StartAt | BarKind::PagesFrom => (["Number", ""], Default::default(), false),
            BarKind::NewStyle => (["Name of the style", ""], Default::default(), false),
            BarKind::RenameStyle => {
                let name = e.para_state().style.map_or(String::new(), |s| s.1);
                (["Name of the style", ""], [name, String::new()], false)
            }
            _ => {
                let chosen = Some(e.selected_text())
                    .filter(|t| finds && !t.is_empty() && !t.contains('\n') && t.len() < 200);
                let text = chosen.unwrap_or(looked_for);
                (["Find", "Replace with"], [text, String::new()], false)
            }
        };
        let counts = match kind {
            BarKind::Count => e.counts(),
            _ => Counts::default(),
        };
        // What was typed as the new text stays from find to replace.
        let kept = self.bar.take().filter(|b| finds && b.finds());
        let [first, second] = [0, 1].map(|i| {
            cx.new(|cx| {
                let mut p = Prompt::search(hints[i], cx);
                p.set_text(&texts[i], cx);
                p
            })
        });
        let watch = cx.observe(&first, |v: &mut Self, first, cx| {
            let text = first.read(cx).text().to_string();
            if v.bar.as_ref().is_some_and(Bar::finds) && v.finding.0 != text {
                v.finding.0 = text;
                v.look_for(cx);
            }
        });
        let to = match kind {
            // The text is there already: only the address is missing.
            BarKind::Link if !texts[0].is_empty() => &second,
            _ => &first,
        };
        match kind {
            BarKind::Count => window.focus(&self.focus, cx),
            _ => window.focus(&to.focus_handle(cx), cx),
        }
        self.bar = Some(Bar {
            kind,
            first,
            second: kept.map_or(second, |b| b.second),
            counts,
            linked,
            note: String::new(),
            _watch: watch,
        });
        if finds {
            self.finding.0 = texts[0].clone();
            self.look_for(cx);
        } else if let Some(e) = self.word_mut() {
            e.set_find("", FindOptions::default());
        }
        cx.notify();
    }

    pub(super) fn close_bar(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.bar = None;
        if let Some(e) = self.word_mut() {
            e.set_find("", FindOptions::default());
        }
        w.focus(&self.focus, cx);
        cx.notify();
    }

    /// Marks what is looked for and selects the first from the caret on.
    fn look_for(&mut self, cx: &mut Context<Self>) {
        let (text, options) = self.finding.clone();
        if let Some(b) = &mut self.bar {
            b.note.clear();
        }
        if let Some(e) = self.word_mut() {
            e.set_find(&text, options);
            if !text.is_empty() {
                e.find_here();
            }
        }
        cx.notify();
    }

    /// F3: the next place of what was looked for last.
    /// The bar that finds text is open.
    pub(super) fn is_finding(&self) -> bool {
        self.bar.as_ref().is_some_and(Bar::finds)
    }

    pub(super) fn find_again(&mut self, forward: bool, w: &mut Window, cx: &mut Context<Self>) {
        let (text, options) = self.finding.clone();
        if text.is_empty() {
            return self.open_bar(BarKind::Find, w, cx);
        }
        if let Some(b) = &mut self.bar {
            b.note.clear();
        }
        let open = self.bar.as_ref().is_some_and(Bar::finds);
        let Some(e) = self.word_mut() else { return };
        e.set_find(&text, options);
        e.find_next(forward);
        if !open {
            e.set_find("", FindOptions::default());
        }
        self.selection_changed(w, cx);
    }

    /// Tab goes between the two boxes.
    fn switch_box(&mut self, _: &BarSwitch, w: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &self.bar else { return };
        let first = b.first.focus_handle(cx);
        if matches!(b.kind, BarKind::Link | BarKind::Replace) && first.is_focused(w) {
            w.focus(&b.second.focus_handle(cx), cx);
        } else {
            w.focus(&first, cx);
        }
    }

    fn bar_enter(&mut self, _: &BarEnter, w: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &self.bar else { return };
        match b.kind {
            BarKind::Link => self.apply_link(w, cx),
            BarKind::StartAt | BarKind::PagesFrom => self.start_list_at(w, cx),
            BarKind::NewStyle | BarKind::RenameStyle => self.apply_name(w, cx),
            BarKind::Replace if b.second.focus_handle(cx).is_focused(w) => self.replace_one(w, cx),
            _ => self.find_again(true, w, cx),
        }
    }

    fn bar_back(&mut self, _: &BarBack, w: &mut Window, cx: &mut Context<Self>) {
        if self.bar.as_ref().is_some_and(Bar::finds) {
            self.find_again(false, w, cx);
        }
    }

    fn apply_link(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &self.bar else { return };
        let text = b.first.read(cx).text().to_string();
        let address = b.second.read(cx).text().to_string();
        let done = self.word_mut().is_some_and(|e| e.set_link(&text, &address));
        if done {
            self.close_bar(w, cx);
            self.changed(w, cx);
        } else if let Some(b) = &mut self.bar {
            b.note = "Not a web or e-mail address".into();
            cx.notify();
        }
    }

    fn start_list_at(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &mut self.bar else { return };
        match number(b.first.read(cx).text()) {
            Some(n) => {
                let pages = b.kind == BarKind::PagesFrom;
                self.word_edit(w, cx, |e| match pages {
                    true => e.set_page_numbering(e.page_numbering().0, Some(n)),
                    false => {
                        e.restart_list(n);
                    }
                });
                self.close_bar(w, cx);
            }
            None => {
                b.note = "A number from 0 to 32767".into();
                cx.notify();
            }
        }
    }

    fn apply_name(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &self.bar else { return };
        let (kind, name) = (b.kind, b.first.read(cx).text().to_string());
        if self.name_style(kind, &name, w, cx) {
            self.close_bar(w, cx);
        } else if let Some(b) = &mut self.bar {
            b.note = "Another name, please: this one is taken or has a comma".into();
            cx.notify();
        }
    }

    /// Text that changes no longer has the counts in the bar.
    pub(super) fn drop_counts(&mut self) {
        self.bar.take_if(|b| b.kind == BarKind::Count);
    }

    fn remove_link(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.word_edit(w, cx, |e| e.remove_link());
        self.close_bar(w, cx);
    }

    fn replace_one(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &self.bar else { return };
        let with = b.second.read(cx).text().to_string();
        self.word_edit(w, cx, |e| {
            e.replace_one(&with);
        });
    }

    fn replace_every(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &self.bar else { return };
        let with = b.second.read(cx).text().to_string();
        let mut n = 0;
        self.word_edit(w, cx, |e| n = e.replace_all(&with));
        if let Some(b) = &mut self.bar {
            b.note = match n {
                1 => "1 place changed".to_string(),
                n => format!("{} places changed", grouped(n)),
            };
        }
    }

    /// "3 of 12" beside the box.
    fn found(&mut self) -> String {
        let empty = self.finding.0.is_empty();
        let Some(e) = self.word_mut().filter(|_| !empty) else {
            return String::new();
        };
        let s = e.find_state();
        match (s.count, s.current) {
            (0, _) => "Not found".into(),
            (n, Some(i)) => format!("{} of {}", grouped(i), grouped(n)),
            (1, None) => "1 match".into(),
            (n, None) => format!("{} matches", grouped(n)),
        }
    }

    pub(super) fn render_bar(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let b = self.bar.as_ref()?;
        let kind = b.kind;
        let (first, second, linked) = (b.first.clone(), b.second.clone(), b.linked);
        let (note, counts) = (b.note.clone(), b.counts);
        let note = match b.finds() && note.is_empty() {
            true => self.found(),
            false => note,
        };
        let options = self.finding.1;
        let field = |p: Entity<Prompt>, wide: f32| {
            div()
                .w(px(wide))
                .px_1p5()
                .py_0p5()
                .h(px(26.))
                .border_1()
                .border_color(rgb(theme::BORDER))
                .rounded_sm()
                .bg(rgb(theme::SURFACE))
                .child(p)
        };
        let bar = div()
            .key_context("WordBar")
            .on_action(cx.listener(Self::bar_enter))
            .on_action(cx.listener(Self::bar_back))
            .on_action(cx.listener(Self::switch_box))
            .on_action(cx.listener(|v, _: &BarClose, w, cx| v.close_bar(w, cx)))
            .on_action(cx.listener(|v, _: &super::commands::Find, w, cx| {
                v.open_bar(BarKind::Find, w, cx);
            }))
            .on_action(cx.listener(|v, _: &super::commands::Replace, w, cx| {
                v.open_bar(BarKind::Replace, w, cx);
            }))
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .px_3()
            .py_1p5()
            .bg(rgb(theme::PANEL))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT));
        let bar = match kind {
            BarKind::Link => bar
                .child("Text")
                .child(field(first, 200.0))
                .child("Address")
                .child(field(second, 300.0))
                .child(
                    button("link-apply", "Apply", false)
                        .on_click(cx.listener(|v, _, w, cx| v.apply_link(w, cx))),
                )
                .children(linked.then(|| {
                    button("link-remove", "Remove link", false)
                        .on_click(cx.listener(|v, _, w, cx| v.remove_link(w, cx)))
                })),
            BarKind::StartAt | BarKind::PagesFrom => {
                let label = match kind {
                    BarKind::StartAt => "Start at",
                    _ => "The first page of this section has the number",
                };
                bar.child(label).child(field(first, 100.0)).child(
                    button("start-apply", "Apply", false)
                        .on_click(cx.listener(|v, _, w, cx| v.start_list_at(w, cx))),
                )
            }
            BarKind::NewStyle | BarKind::RenameStyle => {
                let label = match kind {
                    BarKind::NewStyle => "New style like this paragraph",
                    _ => "Rename the style",
                };
                bar.child(label).child(field(first, 240.0)).child(
                    button("name-apply", "Apply", false)
                        .on_click(cx.listener(|v, _, w, cx| v.apply_name(w, cx))),
                )
            }
            BarKind::Count => {
                let rows = [
                    ("Pages", counts.pages),
                    ("Words", counts.words),
                    ("Letters", counts.letters),
                    ("Letters without spaces", counts.letters_without_spaces),
                    ("Paragraphs", counts.paragraphs),
                    ("Lines", counts.lines),
                ];
                bar.children(rows.map(|(name, n)| {
                    div()
                        .flex()
                        .gap_1()
                        .pr_3()
                        .child(div().text_color(rgb(theme::MUTED)).child(name))
                        .child(grouped(n))
                }))
            }
            BarKind::Find | BarKind::Replace => {
                let toggle = |id, label, on, set: fn(&mut FindOptions), cx: &mut Context<Self>| {
                    button(id, label, on).on_click(cx.listener(move |v, _, _, cx| {
                        set(&mut v.finding.1);
                        v.look_for(cx);
                    }))
                };
                let bar = bar
                    .child(field(first, 220.0))
                    .child(
                        button("find-back", "Previous", false)
                            .on_click(cx.listener(|v, _, w, cx| v.find_again(false, w, cx))),
                    )
                    .child(
                        button("find-next", "Next", false)
                            .on_click(cx.listener(|v, _, w, cx| v.find_again(true, w, cx))),
                    )
                    .child(toggle(
                        "match-case",
                        "Match case",
                        options.match_case,
                        |o| o.match_case = !o.match_case,
                        cx,
                    ))
                    .child(toggle(
                        "whole-words",
                        "Whole words",
                        options.whole_word,
                        |o| o.whole_word = !o.whole_word,
                        cx,
                    ));
                if kind == BarKind::Replace {
                    bar.child(field(second, 200.0))
                        .child(
                            button("replace-one", "Replace", false)
                                .on_click(cx.listener(|v, _, w, cx| v.replace_one(w, cx))),
                        )
                        .child(
                            button("replace-all", "Replace all", false)
                                .on_click(cx.listener(|v, _, w, cx| v.replace_every(w, cx))),
                        )
                } else {
                    bar.child(
                        button("show-replace", "Replace...", false).on_click(
                            cx.listener(|v, _, w, cx| v.open_bar(BarKind::Replace, w, cx)),
                        ),
                    )
                }
            }
        };
        Some(
            bar.child(div().flex_1().text_color(rgb(theme::MUTED)).child(note))
                .child(
                    button("close-bar", "Close", false)
                        .on_click(cx.listener(|v, _, w, cx| v.close_bar(w, cx))),
                ),
        )
    }
}

impl Bar {
    fn finds(&self) -> bool {
        matches!(self.kind, BarKind::Find | BarKind::Replace)
    }
}

#[cfg(test)]
mod tests {
    use super::{grouped, number};

    #[test]
    fn a_list_starts_with_a_number_in_either_script() {
        assert_eq!(number(" 12 "), Some(12));
        assert_eq!(number("१२"), Some(12));
        assert_eq!(number("40000"), None);
        assert_eq!(number("two"), None);
        assert_eq!(number(""), None);
    }

    #[test]
    fn numbers_are_grouped_by_thousands() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(1234567), "1,234,567");
    }
}
