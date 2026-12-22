//! What makes the document hard to use for some people, beside the page,
//! each with a button that mends it.

use std::rc::Rc;
use std::time::Duration;

use ed_editor::rich::{AccessFinding, AccessKind};
use ed_ui::pane::{self, Pane};
use ed_ui::prompt::{Prompt, Submitted};
use ed_ui::theme::{self, rgb};
use gpui::{
    App, Context, Div, Entity, FocusHandle, Focusable, FontWeight, MouseButton, Stateful,
    Subscription, Window, div, prelude::*, px,
};

use super::DocumentView;
use super::bar::{button, grouped};

const ID: &str = "accessibility";
/// So many of a kind are listed; the others follow when these are mended.
const LISTED: usize = 40;
const PAUSE: Duration = Duration::from_millis(500);

struct Asked {
    finding: AccessFinding,
    prompt: Entity<Prompt>,
    _sent: Subscription,
}

pub(super) struct AccessPane {
    document: Entity<DocumentView>,
    focus: FocusHandle,
    found: Rc<Vec<AccessFinding>>,
    /// The number of changes the list was made at.
    made: Option<u64>,
    waiting: bool,
    chosen: Option<AccessFinding>,
    asked: Option<Asked>,
    _watch: Subscription,
}

impl DocumentView {
    pub(super) fn access_open(&self) -> bool {
        self.access_pane.upgrade().is_some()
    }

    pub(super) fn toggle_access(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.access_open() {
            pane::hide(ID, window, cx);
            return cx.notify();
        }
        let document = cx.entity();
        let view = cx.new(|cx| AccessPane::new(document, cx));
        self.access_pane = view.downgrade();
        let own = cx.entity().downgrade();
        let pane = Pane::new(ID, "Accessibility", "accessibility", view, cx);
        let pane = pane.on_close(move |_, cx| {
            // The button in the ribbon is no longer pressed.
            let _ = own.update(cx, |_, cx| cx.notify());
        });
        pane::show(pane, window, cx);
        cx.notify();
    }
}

impl AccessPane {
    fn new(document: Entity<DocumentView>, cx: &mut Context<Self>) -> Self {
        let watch = cx.observe(&document, |_, _, cx| cx.notify());
        AccessPane {
            document,
            focus: cx.focus_handle(),
            found: Rc::default(),
            made: None,
            waiting: false,
            chosen: None,
            asked: None,
            _watch: watch,
        }
    }

    /// Searches again when the document changed, after a pause unless `now`.
    fn refresh(&mut self, now: bool, cx: &mut Context<Self>) {
        let Some(e) = self.document.read(cx).word() else {
            return;
        };
        let state = Some(e.changes());
        if self.made == state {
            return;
        }
        if self.made.is_some() && !now {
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
        self.found = Rc::new(e.access_findings());
        self.made = state;
    }

    fn go_to(&mut self, f: &AccessFinding, w: &mut Window, cx: &mut Context<Self>) {
        self.chosen = Some(f.clone());
        self.document.update(cx, |v, cx| {
            if v.word_mut().is_some_and(|e| e.go_to_finding(f)) {
                w.focus(&v.focus, cx);
                v.selection_changed(w, cx);
            }
        });
        cx.notify();
    }

    fn mend(&mut self, f: &AccessFinding, w: &mut Window, cx: &mut Context<Self>) {
        self.go_to(f, w, cx);
        if let Some(hint) = f.kind.asks() {
            let prompt = cx.new(|cx| Prompt::new(hint, cx).keeps_enter());
            let sent = cx.subscribe_in(&prompt, w, |pane, _, s: &Submitted, w, cx| {
                if let Some(asked) = pane.asked.take() {
                    pane.fix(&asked.finding, &s.0, w, cx);
                }
            });
            w.focus(&prompt.focus_handle(cx), cx);
            self.asked = Some(Asked {
                finding: f.clone(),
                prompt,
                _sent: sent,
            });
            return;
        }
        self.fix(f, "", w, cx);
    }

    fn fix(&mut self, f: &AccessFinding, text: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.asked = None;
        self.document.update(cx, |v, cx| {
            v.word_edit(w, cx, |e| {
                e.fix_finding(f, text);
            });
            w.focus(&v.focus, cx);
        });
        self.refresh(true, cx);
        cx.notify();
    }

    fn fix_all(&mut self, kind: AccessKind, w: &mut Window, cx: &mut Context<Self>) {
        self.asked = None;
        self.document.update(cx, |v, cx| {
            v.word_edit(w, cx, |e| {
                e.fix_findings(kind);
            });
        });
        self.refresh(true, cx);
        cx.notify();
    }

    /// Of one picture without a description, or of all.
    fn make_decorative(
        &mut self,
        f: Option<&AccessFinding>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.asked = None;
        self.document.update(cx, |v, cx| {
            v.word_edit(w, cx, |e| {
                e.make_decorative(f);
            });
        });
        self.refresh(true, cx);
        cx.notify();
    }

    fn render_kind(
        &self,
        kind: AccessKind,
        found: &[(usize, &AccessFinding)],
        can_edit: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let all = (can_edit && kind.asks().is_none() && found.len() > 1).then(|| {
            button(("fix-all", kind as usize), "Mend all", false)
                .flex_none()
                .on_click(cx.listener(move |v, _, w, cx| v.fix_all(kind, w, cx)))
        });
        let pictures = can_edit && kind == AccessKind::NoDescription && found.len() > 1;
        let decorative = pictures.then(|| {
            button("all-decorative", "All decorative", false)
                .flex_none()
                .on_click(cx.listener(|v, _, w, cx| v.make_decorative(None, w, cx)))
        });
        let head = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{} ({})", kind.title(), grouped(found.len()))),
            )
            .children(all)
            .children(decorative);
        let rows = found.iter().take(LISTED);
        let rows = rows.map(|(i, f)| self.render_finding(*i, f, can_edit, cx));
        let rows: Vec<_> = rows.collect();
        let more = found.len().checked_sub(LISTED).filter(|n| *n > 0).map(|n| {
            div()
                .px_2()
                .text_color(rgb(theme::MUTED))
                .child(format!("and {} more", grouped(n)))
        });
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(head)
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::MUTED))
                    .child(kind.why()),
            )
            .children(rows)
            .children(more)
    }

    fn render_finding(
        &self,
        i: usize,
        f: &AccessFinding,
        can_edit: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let on = self.chosen.as_ref() == Some(f);
        let asked = self.asked.as_ref().filter(|a| a.finding == *f);
        let (go, mend) = (f.clone(), f.clone());
        let fix = (can_edit && asked.is_none()).then(|| {
            button(("fix", i), f.kind.fix(), false)
                .flex_none()
                .text_size(px(11.))
                .on_click(cx.listener(move |v, _, w, cx| {
                    cx.stop_propagation();
                    v.mend(&mend, w, cx);
                }))
        });
        // A picture that says nothing needs no words.
        let skip = (can_edit && on && f.kind == AccessKind::NoDescription).then(|| {
            let f = f.clone();
            button(("decorative", i), "Only decorative", false)
                .flex_none()
                .text_size(px(11.))
                .on_click(cx.listener(move |v, _, w, cx| {
                    cx.stop_propagation();
                    v.make_decorative(Some(&f), w, cx);
                }))
        });
        let answer =
            asked.map(|a| {
                let prompt = a.prompt.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    // The page keeps its selection, and the box the keyboard.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(theme::FOCUS))
                            .bg(rgb(theme::SURFACE))
                            .child(a.prompt.clone()),
                    )
                    .child(button(("answer", i), "OK", false).flex_none().on_click(
                        move |_, _, cx| {
                            cx.stop_propagation();
                            prompt.update(cx, |p, cx| p.submit(cx));
                        },
                    ))
            });
        div()
            .id(("finding", i))
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .map(|d| match on {
                true => d.bg(rgb(theme::SELECTED)),
                false => d.hover(|d| d.bg(rgb(theme::HOVER))),
            })
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_click(cx.listener(move |v, _, w, cx| v.go_to(&go, w, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().flex_1().min_w_0().truncate().child(f.text.clone()))
                    .children(fix),
            )
            .children(answer)
            .children(skip.map(|b| div().flex().child(b)))
    }
}

impl Focusable for AccessPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for AccessPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh(false, cx);
        let can_edit = self.document.read(cx).word().is_some_and(|e| e.can_edit());
        let found = self.found.clone();
        let of = |kind| {
            let these = found
                .iter()
                .enumerate()
                .filter(move |(_, f)| f.kind == kind);
            these.collect::<Vec<_>>()
        };
        let mut parts = Vec::new();
        for kind in AccessKind::ALL {
            let these = of(kind);
            if !these.is_empty() {
                parts.push(self.render_kind(kind, &these, can_edit, cx));
            }
        }
        let good = parts.is_empty().then(|| {
            div()
                .text_color(rgb(theme::MUTED))
                .child("Nothing to mend. Everybody can use this document well.")
        });
        div()
            .id("access")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .gap_4()
            .size_full()
            .p_2()
            .overflow_y_scroll()
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .children(good)
            .children(parts)
    }
}
