//! The bar over the slide: find and replace, or the address of a link.

use ed_slides::{Query, link_text, parse_link};
use ed_ui::names::Named;
use ed_ui::prompt::Prompt;
use ed_ui::theme;
use gpui::{
    AppContext, Context, Div, ElementId, Entity, Focusable, KeyBinding, MouseButton, SharedString,
    Stateful, Subscription, Window, actions, div, prelude::*, px as gpx, rgb,
};

use super::SlidesView;

pub const BAR: &str = "SlideBar";

actions!(slide_bar, [BarEnter, BarBack, BarClose, BarSwitch]);

pub fn key_bindings() -> Vec<KeyBinding> {
    // More telling than the box's own Enter, which would send its text.
    let c = Some("SlideBar > Prompt");
    vec![
        KeyBinding::new("enter", BarEnter, c),
        KeyBinding::new("shift-enter", BarBack, c),
        KeyBinding::new("f3", BarEnter, c),
        KeyBinding::new("shift-f3", BarBack, c),
        KeyBinding::new("tab", BarSwitch, c),
        KeyBinding::new("shift-tab", BarSwitch, c),
        KeyBinding::new("escape", BarClose, c),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKind {
    Find,
    Replace,
    Link,
}

pub struct Bar {
    kind: BarKind,
    /// The text to find, or the address.
    first: Entity<Prompt>,
    with: Entity<Prompt>,
    query: Query,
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

impl SlidesView {
    /// Opens the bar, or turns the open one into this kind.
    pub(super) fn open_bar(&mut self, kind: BarKind, window: &mut Window, cx: &mut Context<Self>) {
        if kind == BarKind::Link && !self.editor.can_link() {
            return;
        }
        let (hint, start) = match kind {
            BarKind::Link => (
                "Web or e-mail address, or \"slide 3\"",
                self.editor
                    .current_link()
                    .map(|l| link_text(&l, self.editor.presentation())),
            ),
            _ => {
                let chosen = self.editor.selected_text();
                let kept = self.bar.as_ref().filter(|b| b.kind != BarKind::Link);
                let start = match kept {
                    Some(b) if chosen.is_empty() => Some(b.first.read(cx).text().to_string()),
                    _ => Some(chosen).filter(|c| !c.contains('\n')),
                };
                ("Find", start)
            }
        };
        let first = cx.new(|cx| {
            let mut p = Prompt::search(hint, cx);
            p.set_text(&start.unwrap_or_default(), cx);
            p
        });
        let watch = cx.observe(&first, |v: &mut Self, first, cx| {
            let text = first.read(cx).text().to_string();
            if let Some(b) = &mut v.bar
                && b.query.text != text
            {
                b.query.text = text;
                b.note.clear();
                cx.notify();
            }
        });
        let old = self.bar.take();
        window.focus(&first.focus_handle(cx), cx);
        self.bar = Some(Bar {
            kind,
            query: Query {
                text: first.read(cx).text().to_string(),
                ..old.as_ref().map(|b| b.query.clone()).unwrap_or_default()
            },
            first,
            with: match old {
                Some(b) => b.with,
                None => cx.new(|cx| Prompt::search("Replace with", cx)),
            },
            note: String::new(),
            _watch: watch,
        });
        cx.notify();
    }

    pub(super) fn close_bar(&mut self, _: &BarClose, w: &mut Window, cx: &mut Context<Self>) {
        self.bar = None;
        w.focus(&self.focus, cx);
        cx.notify();
    }

    /// Tab goes between the two boxes.
    fn switch_box(&mut self, _: &BarSwitch, w: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &self.bar else { return };
        let first = b.first.focus_handle(cx);
        if b.kind == BarKind::Replace && first.is_focused(w) {
            w.focus(&b.with.focus_handle(cx), cx);
        } else {
            w.focus(&first, cx);
        }
    }

    fn bar_enter(&mut self, _: &BarEnter, w: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &self.bar else { return };
        if b.kind == BarKind::Link {
            return self.apply_link(w, cx);
        }
        if b.kind == BarKind::Replace && b.with.focus_handle(cx).is_focused(w) {
            return self.replace_one(w, cx);
        }
        self.find(false, w, cx);
    }

    fn bar_back(&mut self, _: &BarBack, w: &mut Window, cx: &mut Context<Self>) {
        if self.bar.as_ref().is_some_and(|b| b.kind != BarKind::Link) {
            self.find(true, w, cx);
        }
    }

    fn apply_link(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &mut self.bar else { return };
        match parse_link(&b.query.text, self.editor.presentation()) {
            Ok(target) => {
                let r = self.editor.set_link(Some(target));
                self.close_bar(&BarClose, w, cx);
                self.report(r, w, cx);
            }
            Err(why) => {
                b.note = why;
                cx.notify();
            }
        }
    }

    fn remove_link(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let r = self.editor.set_link(None);
        self.close_bar(&BarClose, w, cx);
        self.report(r, w, cx);
    }

    fn say_found(&mut self, found: Option<(usize, usize)>) {
        if let Some(b) = &mut self.bar {
            b.note = match found {
                Some((n, all)) => format!("{n} of {all}"),
                None => "Not found".into(),
            };
        }
    }

    pub(super) fn find(&mut self, back: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(query) = self.bar.as_ref().map(|b| b.query.clone()) else {
            return;
        };
        if query.text.is_empty() {
            return;
        }
        let found = self.editor.find_next(&query, back);
        self.say_found(found);
        self.changed(w, cx);
    }

    fn replace_one(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &self.bar else { return };
        let with = b.with.read(cx).text().to_string();
        match self.editor.replace_next(&b.query.clone(), &with) {
            Ok(found) => {
                self.say_found(found);
                self.changed(w, cx);
            }
            Err(e) => self.report(Err(e), w, cx),
        }
    }

    fn replace_every(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &mut self.bar else { return };
        let with = b.with.read(cx).text().to_string();
        let r = self.editor.replace_all(&b.query, &with).map(|n| {
            b.note = match n {
                1 => "1 place changed".to_string(),
                n => format!("{n} places changed"),
            };
        });
        self.report(r, w, cx);
    }

    pub(super) fn render_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let b = self.bar.as_ref()?;
        let field = |p: &Entity<Prompt>, wide: f32| {
            div()
                .w(gpx(wide))
                .px_1p5()
                .py_0p5()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .rounded_sm()
                .bg(rgb(theme::SURFACE))
                .child(p.clone())
        };
        let bar = div()
            .key_context(BAR)
            .on_action(cx.listener(Self::bar_enter))
            .on_action(cx.listener(Self::bar_back))
            .on_action(cx.listener(Self::switch_box))
            .on_action(cx.listener(Self::close_bar))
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
            .text_size(gpx(13.))
            .text_color(rgb(theme::TEXT));
        let bar = if b.kind == BarKind::Link {
            bar.child("Link to")
                .child(field(&b.first, 360.0))
                .child(
                    button("link-apply", "Apply", false)
                        .on_click(cx.listener(|v, _, w, cx| v.apply_link(w, cx))),
                )
                .children(self.editor.current_link().map(|_| {
                    button("link-remove", "Remove link", false)
                        .on_click(cx.listener(|v, _, w, cx| v.remove_link(w, cx)))
                }))
        } else {
            let bar = bar
                .child(field(&b.first, 220.0))
                .child(
                    button("find-back", "Previous", false)
                        .on_click(cx.listener(|v, _, w, cx| v.find(true, w, cx))),
                )
                .child(
                    button("find-next", "Next", false)
                        .on_click(cx.listener(|v, _, w, cx| v.find(false, w, cx))),
                )
                .child(
                    button("match-case", "Match case", b.query.match_case).on_click(cx.listener(
                        |v, _, _, cx| {
                            if let Some(b) = &mut v.bar {
                                b.query.match_case = !b.query.match_case;
                            }
                            cx.notify();
                        },
                    )),
                )
                .child(
                    button("whole-words", "Whole words", b.query.whole_words).on_click(
                        cx.listener(|v, _, _, cx| {
                            if let Some(b) = &mut v.bar {
                                b.query.whole_words = !b.query.whole_words;
                            }
                            cx.notify();
                        }),
                    ),
                );
            if b.kind == BarKind::Replace {
                bar.child(field(&b.with, 200.0))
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
                    button("show-replace", "Replace...", false)
                        .on_click(cx.listener(|v, _, w, cx| v.open_bar(BarKind::Replace, w, cx))),
                )
            }
        };
        Some(
            bar.child(
                div()
                    .flex_1()
                    .text_color(rgb(theme::MUTED))
                    .child(b.note.clone()),
            )
            .child(
                button("close-bar", "Close", false)
                    .on_click(cx.listener(|v, _, w, cx| v.close_bar(&BarClose, w, cx))),
            ),
        )
    }
}
