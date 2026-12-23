//! The settings page for what a question may cost and how long an answer
//! may get.

use gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px};

use crate::ai_settings::{AiSettings, ServiceEvent};
use crate::controls::{field, label, muted, small_button};
use crate::theme::{self, rgb};

/// Both as they are typed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LimitsState {
    pub money: SharedString,
    pub answer: SharedString,
    pub problem: Option<SharedString>,
}

impl AiSettings {
    pub(crate) fn save_limits(&mut self, cx: &mut Context<Self>) {
        let money = self.money.read(cx).text().to_owned();
        let answer = self.answer.read(cx).text().to_owned();
        cx.emit(ServiceEvent::Limits { money, answer });
    }

    pub(crate) fn limits_page(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let s = self.limits();
        let typed = self.money.read(cx).text().trim() != s.money.as_ref()
            || self.answer.read(cx).text().trim() != s.answer.as_ref();
        let line = |name: &'static str, prompt| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(label(name))
                .child(div().flex().w(px(130.)).child(field(prompt)))
        };
        div()
            .id("ai-limits")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .max_w(px(620.))
            .flex()
            .flex_col()
            .gap_4()
            .when_some(s.problem.clone(), |d, why| {
                d.child(div().text_color(rgb(theme::BAD)).child(why))
            })
            .child(line("Most that one question may cost, in dollars", self.money.clone()))
            .child(muted(
                "An answer that reaches it is stopped at once. What was suggested so far stays, and Continue allows as much again. Pictures by AI have a limit of their own.",
            ))
            .child(line("Longest answer, in tokens", self.answer.clone()))
            .child(muted(
                "What the model thinks counts too at most services. 1,000 tokens are about 750 English words, or about 400 in Nepali. A smaller limit of the model itself wins.",
            ))
            .child(
                div().flex().child(
                    small_button("save-limits", "Save", typed)
                        .on_click(cx.listener(|this, _, _, cx| this.save_limits(cx))),
                ),
            )
    }
}
