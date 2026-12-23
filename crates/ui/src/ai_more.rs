//! What the AI settings have besides the services, each on a page of its own.

use gpui::{Context, Div, Focusable, Stateful, div, prelude::*, px};

use crate::ai_pictures::PaintChange;
use crate::ai_settings::{AiSettings, ServiceEvent};
use crate::controls::{muted, small_button};
use crate::names::Named;
use crate::theme::{self, rgb};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiPage {
    #[default]
    Services,
    Instructions,
    Pictures,
    Web,
    Limits,
}

const PAGES: [(AiPage, &str); 5] = [
    (AiPage::Services, "Services and models"),
    (AiPage::Instructions, "Instructions for all documents"),
    (AiPage::Pictures, "Pictures by AI"),
    (AiPage::Web, "Web search"),
    (AiPage::Limits, "Limits"),
];

impl AiSettings {
    pub(crate) fn pages(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_none()
            .gap_4()
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .children(PAGES.iter().enumerate().map(|(i, (page, name))| {
                let (page, here) = (*page, *page == self.page);
                div()
                    .id(("ai-page", i))
                    .named(*name)
                    .pb_1()
                    .cursor_pointer()
                    .border_b_2()
                    .border_color(rgb(if here { theme::FOCUS } else { theme::SURFACE }))
                    .when(!here, |d| d.text_color(rgb(theme::MUTED)))
                    .child(*name)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.go_to(page, cx);
                        if page == AiPage::Instructions {
                            window.focus(&this.rules.focus_handle(cx), cx);
                        }
                    }))
            }))
    }

    pub fn go_to(&mut self, page: AiPage, cx: &mut Context<Self>) {
        self.page = page;
        if page == AiPage::Instructions {
            let text = self.rules_kept().to_owned();
            self.rules.update(cx, |p, cx| {
                p.set_most(Some(360.), cx);
                p.set_text(&text, cx);
            });
        }
        if page == AiPage::Pictures {
            cx.emit(ServiceEvent::Paint(PaintChange::Shown));
        }
        cx.notify();
    }

    pub(crate) fn instructions_page(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let changed = self.rules.read(cx).text().trim() != self.rules_kept();
        div()
            .id("ai-instructions")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .max_w(px(620.))
            .flex()
            .flex_col()
            .gap_3()
            .child("What the AI must follow in every document, in all it does:")
            .child(div().flex().child(crate::controls::field(self.rules.clone())))
            .child(
                div().flex().child(
                    small_button("save-all-rules", "Save", changed).on_click(cx.listener(
                        |this, _, _, cx| {
                            let text = this.rules.read(cx).text().trim().to_owned();
                            cx.emit(ServiceEvent::SaveRules(text));
                        },
                    )),
                ),
            )
            .child(muted(
                "They are sent with every question, at most 8,000 characters together with those of the document. What the document itself says wins: open them with Instructions in the chat.",
            ))
    }
}
