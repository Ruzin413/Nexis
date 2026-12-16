//! AI chat panel, laid out like the one in Visual Studio Code.

use gpui::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, SharedString,
    Stateful, Window, div, prelude::*, px, rgb,
};

use crate::icons::icon;
use crate::prompt::{Prompt, Submitted};
use crate::theme;

#[derive(Clone, Copy, PartialEq)]
pub enum Author {
    User,
    Assistant,
}

struct Message {
    author: Author,
    text: SharedString,
}

pub enum ChatEvent {
    Send(String),
    Close,
}

pub struct Chat {
    prompt: Entity<Prompt>,
    messages: Vec<Message>,
    /// Shown as the attached context, such as `Document1`.
    document: SharedString,
    suggestions: [&'static str; 3],
}

impl EventEmitter<ChatEvent> for Chat {}

impl Focusable for Chat {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.prompt.focus_handle(cx)
    }
}

impl Chat {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let prompt = cx.new(|cx| Prompt::new("Ask AI to write, edit or explain...", cx));
        cx.subscribe(&prompt, |this, _, Submitted(text), cx| {
            this.push(Author::User, text.clone(), cx);
            cx.emit(ChatEvent::Send(text.clone()));
        })
        .detach();
        cx.observe(&prompt, |_, _, cx| cx.notify()).detach();
        Self {
            prompt,
            messages: Vec::new(),
            document: "".into(),
            suggestions: [""; 3],
        }
    }

    /// Send a request as if the user had typed it here.
    pub fn send(&mut self, text: &str, cx: &mut Context<Self>) {
        self.prompt.update(cx, |p, cx| {
            p.set_text(text, cx);
            p.submit(cx);
        });
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.messages.clear();
        cx.notify();
    }

    pub fn push(&mut self, author: Author, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.messages.push(Message {
            author,
            text: text.into(),
        });
        cx.notify();
    }

    pub fn set_document(
        &mut self,
        name: impl Into<SharedString>,
        suggestions: [&'static str; 3],
        cx: &mut Context<Self>,
    ) {
        self.document = name.into();
        self.suggestions = suggestions;
        cx.notify();
    }

    fn welcome(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .pt(px(72.))
            .child(icon("sparkles", 30., theme::FOCUS))
            .child(div().text_size(px(17.)).child("Ask about this file"))
            .child(
                div()
                    .text_color(rgb(theme::MUTED))
                    .text_center()
                    .child("AI suggests changes. You accept or reject each one."),
            )
            .child(div().h_2())
            .children(self.suggestions.iter().enumerate().map(|(i, text)| {
                let text = *text;
                div()
                    .id(("suggestion", i))
                    .px_3()
                    .py_1()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .rounded_md()
                    .bg(rgb(theme::SURFACE))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::HOVER)))
                    .child(text)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.prompt.update(cx, |p, cx| p.set_text(text, cx));
                        window.focus(&this.prompt.focus_handle(cx), cx);
                    }))
            }))
    }

    fn message(message: &Message) -> Div {
        let user = message.author == Author::User;
        let (name, image) = if user {
            ("You", "message-square")
        } else {
            ("Editor AI", "sparkles")
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(icon(image, 14., theme::FOCUS))
                    .child(name),
            )
            .child(
                div()
                    .when(user, |d| {
                        d.p_2()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .bg(rgb(theme::SURFACE))
                    })
                    .child(message.text.clone()),
            )
    }

    fn composer(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let focused = self.prompt.focus_handle(cx).is_focused(window);
        let can_send = !self.prompt.read(cx).is_empty();
        let attached = div()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .rounded_md()
            .text_size(px(12.))
            .child(icon("paperclip", 12., theme::MUTED))
            .child(self.document.clone());
        let send = div()
            .id("send")
            .p_1()
            .rounded_md()
            .when(can_send, |d| {
                d.bg(rgb(theme::FOCUS)).cursor_pointer().on_click(
                    cx.listener(|this, _, _, cx| this.prompt.update(cx, |p, cx| p.submit(cx))),
                )
            })
            .child(icon(
                "send-horizontal",
                16.,
                if can_send {
                    theme::SURFACE
                } else {
                    theme::MUTED
                },
            ));
        div()
            .m_3()
            .p_2()
            .flex()
            .flex_none()
            .flex_col()
            .gap_2()
            .rounded_lg()
            .border_1()
            .border_color(rgb(if focused { theme::FOCUS } else { theme::BORDER }))
            .bg(rgb(theme::SURFACE))
            .child(div().flex().child(attached))
            .child(self.prompt.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.))
                    .text_color(rgb(theme::MUTED))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(icon("at-sign", 14., theme::MUTED))
                            .child(dropdown("Agent"))
                            .child(dropdown("Choose model")),
                    )
                    .child(send),
            )
    }
}

fn dropdown(label: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(label)
        .child(icon("chevron-down", 12., theme::MUTED))
}

fn header_button(id: &'static str, name: &str) -> Stateful<Div> {
    div()
        .id(id)
        .p_1()
        .rounded_md()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::HOVER)))
        .child(icon(name, 16., theme::TEXT))
}

impl Render for Chat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let new_chat = header_button("new-chat", "plus").on_click(cx.listener(|this, _, _, cx| {
            this.messages.clear();
            cx.notify();
        }));
        let close = header_button("close-chat", "x")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Close)));
        div()
            .flex()
            .flex_col()
            .w(px(360.))
            .h_full()
            .flex_none()
            .border_l_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::PANEL))
            .text_size(px(13.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .h(px(36.))
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(theme::BORDER))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(theme::MUTED))
                            .child("CHAT"),
                    )
                    .child(div().flex().gap_1().child(new_chat).child(close)),
            )
            .child(
                div()
                    .id("messages")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_4()
                    .py_3()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .when(self.messages.is_empty(), |d| d.child(self.welcome(cx)))
                    .children(self.messages.iter().map(Self::message)),
            )
            .child(self.composer(window, cx))
    }
}
