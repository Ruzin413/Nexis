//! The search of the web by the AI: its settings page, the switch in the
//! chat, and what was searched.

use gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px};

use crate::ai_settings::{AiSettings, ServiceEvent};
use crate::chat::{Chat, ChatEvent};
use crate::controls::{check, choice, label, muted, small_button};
use crate::icons::icon;
use crate::names::Named;
use crate::theme::{self, rgb};

/// What the settings and the chat show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WebState {
    /// The service of the chat.
    pub service: SharedString,
    /// On in every new chat.
    pub on: bool,
    /// On in this chat.
    pub here: bool,
    pub thorough: bool,
    /// Searches for one question, and how many one may choose.
    pub most: u32,
    pub limit: u32,
    /// Why this service cannot search.
    pub missing: Option<SharedString>,
    pub cost: Option<SharedString>,
    /// Fast and thorough differ there.
    pub has_depth: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebChange {
    On(bool),
    Thorough(bool),
    Most(u32),
}

impl AiSettings {
    pub(crate) fn web_page(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let s = self.web();
        let send = |change: WebChange, cx: &mut Context<Self>| {
            cx.emit(ServiceEvent::Web(change));
        };
        let (on, most, limit) = (s.on, s.most, s.limit);
        let depth = |id: &'static str, name: &'static str, thorough: bool| {
            choice(id, name, s.thorough == thorough)
                .on_click(cx.listener(move |_, _, _, cx| send(WebChange::Thorough(thorough), cx)))
        };
        let depths = [
            depth("web-fast", "Fast", false),
            depth("web-thorough", "Thorough", true),
        ];
        let count = |id: &'static str, sign: &'static str, to: u32| {
            small_button(id, sign, false)
                .on_click(cx.listener(move |_, _, _, cx| send(WebChange::Most(to), cx)))
        };
        div()
            .id("ai-web")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .max_w(px(620.))
            .flex()
            .flex_col()
            .gap_4()
            .child(
                check("web-on", "Let the AI search the web", on)
                    .on_click(cx.listener(move |_, _, _, cx| send(WebChange::On(!on), cx))),
            )
            .child(muted(
                "The words it searches for leave this PC. It is told never to put names, numbers or sentences of your file into them unless you ask for that. The sign in the chat switches it for one chat.",
            ))
            .children(s.cost.clone().map(muted))
            .children(s.missing.clone().map(|why| {
                div()
                    .text_color(rgb(theme::BAD))
                    .child(format!("{}: {why}", s.service))
            }))
            .when(s.has_depth, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(label("How it searches"))
                        .child(div().flex().gap_2().children(depths)),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(label("Most searches for one question"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(count("web-fewer", "\u{2212}", most.saturating_sub(1).max(1)))
                            .child(format!("{most}"))
                            .child(count("web-more", "+", (most + 1).min(limit.max(1)))),
                    ),
            )
            .child(muted(
                "What pages say is only information: every change is still yours to accept, and the pages used stand in the chat. Nexis does not open them.",
            ))
    }
}

impl Chat {
    /// Beside Instructions: whether the web is searched in this chat.
    pub(crate) fn web_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let web = &self.state.web;
        let (on, missing) = (web.here, web.missing.is_some());
        let color = if on { theme::FOCUS } else { theme::MUTED };
        let name = match (missing, on) {
            (true, _) => "Web search is not there with this service",
            (_, true) => "Web search is on",
            _ => "Web search is off",
        };
        div()
            .id("web")
            .flex_none()
            .named(name)
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(if on { theme::FOCUS } else { theme::BORDER }))
            .text_size(px(12.))
            .text_color(rgb(if on { theme::TEXT } else { theme::MUTED }))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::HOVER)))
            .when(missing, |d| d.opacity(0.5))
            .child(icon("globe", 12., color))
            .child(if on { "Web on" } else { "Web" })
            .on_click(cx.listener(move |_, _, _, cx| {
                // Where there is none, the settings say why.
                cx.emit(ChatEvent::Web(!on));
            }))
    }

    /// What was searched for and the pages used. The addresses are shown,
    /// never opened.
    pub(crate) fn searched(
        &self,
        words: &[SharedString],
        pages: &[(SharedString, SharedString)],
    ) -> Div {
        let title = match words {
            [] => "Searched the web".to_owned(),
            all => format!("Searched the web: {}", all.join(" \u{b7} ")),
        };
        let pages = pages.iter().map(|(title, url)| {
            div()
                .min_w_0()
                .child(div().line_clamp(2).text_ellipsis().child(title.clone()))
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.))
                        .text_color(rgb(theme::MUTED))
                        .child(url.clone()),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .text_size(px(12.))
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(icon("globe", 12., theme::MUTED))
                    .child(div().flex_1().min_w_0().child(title)),
            )
            .children(pages)
    }
}
