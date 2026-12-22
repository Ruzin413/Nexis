//! Restrict Editing: the bar that says what a protected document allows,
//! asks for the password and ends the protection.

use ed_model::doc::Allowed;
use ed_ui::actions::Restrict;
use ed_ui::prompt::{Prompt, Submitted};
use ed_ui::theme::{self, rgb};
use gpui::{
    AppContext, Context, Div, Entity, Focusable, KeyBinding, Subscription, Window, actions, div,
    prelude::*, px,
};

use super::DocumentView;
use super::bar::button;

actions!(word_protect, [ProtectEnter, ProtectClose]);

pub fn key_bindings() -> Vec<KeyBinding> {
    let c = Some("WordProtect > Prompt");
    vec![
        // The box's own Enter takes no empty password.
        KeyBinding::new("enter", ProtectEnter, c),
        KeyBinding::new("escape", ProtectClose, c),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Start(Allowed),
    Stop,
}

/// The bar while it asks for a password.
pub(super) struct Asking {
    step: Step,
    prompt: Entity<Prompt>,
    wrong: bool,
    _sent: Subscription,
}

fn allowed(r: Restrict) -> Allowed {
    match r {
        Restrict::Reading => Allowed::Nothing,
        Restrict::Comments => Allowed::Comments,
        Restrict::Tracked => Allowed::Tracked,
        Restrict::Forms => Allowed::Forms,
    }
}

pub(super) fn restrict(a: Allowed) -> Restrict {
    match a {
        Allowed::Nothing => Restrict::Reading,
        Allowed::Comments => Restrict::Comments,
        Allowed::Tracked => Restrict::Tracked,
        Allowed::Forms => Restrict::Forms,
    }
}

/// What a protected document lets people do, in a sentence.
fn says(a: Allowed) -> &'static str {
    match a {
        Allowed::Nothing => "This document is protected: it can only be read.",
        Allowed::Comments => "This document is protected: you can add comments.",
        Allowed::Tracked => "This document is protected: all changes are tracked.",
        Allowed::Forms => "This document is protected: you can fill in its form.",
    }
}

impl DocumentView {
    pub(super) fn protect_command(
        &mut self,
        to: Option<Restrict>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(e) = self.word_mut() else { return };
        let step = match to {
            Some(to) => Step::Start(allowed(to)),
            // Without a password there is nothing to ask.
            None if e.unprotect("") => {
                self.protecting = None;
                return self.changed(window, cx);
            }
            None => Step::Stop,
        };
        let hint = match step {
            Step::Start(_) => "Password, if you want one",
            Step::Stop => "Password",
        };
        let prompt = cx.new(|cx| Prompt::masked(hint, cx));
        // The box gives its text only to who listens to it.
        let sent = cx.subscribe_in(&prompt, window, |v, _, s: &Submitted, w, cx| {
            v.password_given(&s.0, w, cx)
        });
        window.focus(&prompt.focus_handle(cx), cx);
        self.protecting = Some(Asking {
            step,
            prompt,
            wrong: false,
            _sent: sent,
        });
        cx.notify();
    }

    /// Enter, or the button.
    fn send_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asking) = &self.protecting else {
            return;
        };
        let prompt = asking.prompt.clone();
        match prompt.read(cx).is_empty() {
            true => self.password_given("", window, cx),
            false => prompt.update(cx, |p, cx| p.submit(cx)),
        }
    }

    fn password_given(&mut self, password: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.protecting.as_ref().map(|a| a.step) else {
            return;
        };
        let Some(e) = self.word_mut() else { return };
        let done = match step {
            Step::Start(allowed) => {
                e.protect(allowed, password);
                true
            }
            Step::Stop => e.unprotect(password),
        };
        if done {
            self.stop_asking(window, cx);
            self.changed(window, cx);
        } else if let Some(asking) = &mut self.protecting {
            asking.wrong = true;
            cx.notify();
        }
    }

    fn stop_asking(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.protecting = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn render_protect(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let refused = self.word_mut()?.take_refused();
        let now = self.word()?.protection().map(|p| p.allowed);
        let bar = div()
            .key_context("WordProtect")
            .on_action(cx.listener(|v, _: &ProtectEnter, w, cx| v.send_password(w, cx)))
            .on_action(cx.listener(|v, _: &ProtectClose, w, cx| v.stop_asking(w, cx)))
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .px_3()
            .py_1p5()
            .bg(rgb(if refused { theme::WARN } else { theme::PANEL }))
            .border_b_1()
            .border_color(rgb(match refused {
                true => theme::WARN_BORDER,
                false => theme::BORDER,
            }))
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT));
        let Some(asking) = &self.protecting else {
            return Some(
                bar.child(div().flex_1().child(says(now?))).child(
                    button("unprotect", "Stop protection", false)
                        .on_click(cx.listener(|v, _, w, cx| v.protect_command(None, w, cx))),
                ),
            );
        };
        let (text, act) = match asking.step {
            Step::Start(Allowed::Nothing) => ("Allow only reading.", "Protect"),
            Step::Start(Allowed::Comments) => ("Allow only comments.", "Protect"),
            Step::Start(Allowed::Tracked) => ("Allow only tracked changes.", "Protect"),
            Step::Start(Allowed::Forms) => ("Allow only filling in forms.", "Protect"),
            Step::Stop => ("The password ends the protection.", "Stop protection"),
        };
        let prompt = asking.prompt.clone();
        let wrong = asking.wrong.then(|| {
            div()
                .text_color(rgb(theme::BAD))
                .child("This is not the password")
        });
        Some(
            bar.child(text)
                .child(
                    div()
                        .w(px(220.))
                        .h(px(26.))
                        .px_1p5()
                        .py_0p5()
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .rounded_sm()
                        .bg(rgb(theme::SURFACE))
                        .child(prompt),
                )
                .child(
                    button("protect-ok", act, false)
                        .on_click(cx.listener(|v, _, w, cx| v.send_password(w, cx))),
                )
                .children(wrong)
                .child(div().flex_1())
                .child(
                    button("protect-cancel", "Cancel", false)
                        .on_click(cx.listener(|v, _, w, cx| v.stop_asking(w, cx))),
                ),
        )
    }
}
