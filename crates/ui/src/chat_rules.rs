//! The user's instructions for the AI, in the chat panel: a page to write
//! them, the question about those that came with a file, and what the model
//! offers to keep.

use gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px};

use crate::chat::{Chat, ChatEvent};
use crate::controls::{muted, small_button};
use crate::icons::icon;
use crate::names::Named;
use crate::theme::{self, rgb};

pub(crate) const HINT: &str =
    "Write in simple English. Our company is called \u{2026} Do not change the prices.";

/// What the panel shows of the instructions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RulesState {
    /// Those of the document itself, whether agreed to or not.
    pub own: SharedString,
    /// Which are sent, such as "this document" and "all documents".
    pub used: Vec<SharedString>,
    /// About how many tokens they are with each question.
    pub tokens: usize,
    /// Longer than what is sent.
    pub cut: bool,
    /// Text the user has not agreed to yet, and where it came with.
    pub unknown: Option<(SharedString, SharedString)>,
    /// They go along with the file, not only on this PC.
    pub in_file: bool,
}

fn small(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(theme::MUTED))
        .child(text.into())
}

impl Chat {
    /// Beside the name of the file: a mark shows that there are some.
    pub(crate) fn rules_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let any = !self.state.rules.used.is_empty();
        let color = if any { theme::FOCUS } else { theme::MUTED };
        div()
            .id("instructions")
            .flex_none()
            .named(if any {
                "Instructions, some are used"
            } else {
                "Instructions"
            })
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .text_size(px(12.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::HOVER)))
            .child(icon("list-checks", 12., color))
            .child("Instructions")
            .on_click(cx.listener(|this, _, window, cx| this.show_rules(window, cx)))
    }

    pub(crate) fn save_rules(&mut self, cx: &mut Context<Self>) {
        let text = self.rules.read(cx).text().trim().to_owned();
        if *text != *self.state.rules.own {
            cx.emit(ChatEvent::SaveRules(text));
        }
    }

    pub(crate) fn rules_view(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let state = &self.state.rules;
        let used = match state.used.as_slice() {
            [] => "None are used yet.".to_owned(),
            all => format!(
                "Used now: those for {}. About {} tokens with every question.",
                all.join(", "),
                state.tokens
            ),
        };
        let kept = match state.in_file {
            true => {
                "They are saved in the file, so others who get it can read them. File > Info takes them out."
            }
            false => "They are kept on this PC, beside the PDF file.",
        };
        div()
            .id("rules")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(self.rules_page(used, kept, cx))
    }

    fn rules_page(&self, used: String, kept: &'static str, cx: &mut Context<Self>) -> Div {
        let state = &self.state.rules;
        div()
            .flex()
            .flex_col()
            .px_4()
            .py_3()
            .gap_3()
            .child("What the AI must follow in everything it does in this document:")
            .child(div().flex().child(crate::controls::field(self.rules.clone())))
            .child(
                div().flex().child(
                    small_button("save-rules", "Save", true).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.save_rules(cx);
                            this.show_chat(window, cx);
                        },
                    )),
                ),
            )
            .child(small(used))
            .when(state.cut, |d| {
                d.child(small("They are longer than 8,000 characters; what is beyond is not sent."))
            })
            .child(small(kept))
            .child(muted(
                "An agent.md in the folder of the file counts for all files there, and Settings > AI has instructions for all documents.",
            ))
    }

    /// Instructions somebody else may have written are shown before use.
    pub(crate) fn rules_question(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (from, text) = self.state.rules.unknown.clone()?;
        Some(
            div()
                .mx_3()
                .mt_2()
                .p_2()
                .flex()
                .flex_none()
                .flex_col()
                .gap_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .bg(rgb(theme::SURFACE))
                .child(format!("{from} brings instructions for the AI. They may be from somebody else, and are not used until you say so:"))
                .child(
                    div()
                        .id("unknown-rules")
                        .max_h(px(120.))
                        .overflow_y_scroll()
                        .p_2()
                        .rounded_md()
                        .bg(rgb(theme::PANEL))
                        .text_size(px(12.))
                        .child(text),
                )
                .child(
                    div().flex().child(
                        small_button("agree-rules", "Use them", true)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::AgreeRules))),
                    ),
                ),
        )
    }

    /// The model offers to keep a wish of the user.
    pub(crate) fn remember(
        &self,
        id: u64,
        rule: &SharedString,
        kept: Option<bool>,
        cx: &mut Context<Self>,
    ) -> Div {
        let answer = |yes: bool| {
            cx.listener(move |_: &mut Self, _: &gpui::ClickEvent, _, cx| {
                cx.emit(ChatEvent::Remember(id, yes));
            })
        };
        let footer = match kept {
            Some(true) => small("Kept in the instructions of this document."),
            Some(false) => small("Not kept."),
            None => div()
                .flex()
                .gap_2()
                .child(small_button(("keep-rule", id), "Remember", true).on_click(answer(true)))
                .child(small_button(("drop-rule", id), "No", false).on_click(answer(false))),
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .child("Remember this for this document?")
            .child(div().text_color(rgb(theme::PROPOSED)).child(rule.clone()))
            .child(footer)
    }
}
