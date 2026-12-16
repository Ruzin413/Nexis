//! Start page: asks what the user wants to work on.

use gpui::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Window, div, img,
    prelude::*, px, rgb,
};

use crate::icons::{LOGO, icon};
use crate::prompt::{Prompt, Submitted};
use crate::shell::Kind;
use crate::theme;

/// Start a new file, with an optional first request for the AI.
pub struct Start {
    pub kind: Kind,
    pub request: Option<String>,
}

pub struct Home {
    prompt: Entity<Prompt>,
}

impl EventEmitter<Start> for Home {}

impl Focusable for Home {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.prompt.focus_handle(cx)
    }
}

impl Home {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let prompt =
            cx.new(|cx| Prompt::new("Describe it, like \"a monthly budget spreadsheet\"...", cx));
        cx.subscribe(&prompt, |_, _, Submitted(text), cx| {
            cx.emit(Start {
                kind: kind_for(text),
                request: Some(text.clone()),
            });
        })
        .detach();
        cx.observe(&prompt, |_, _, cx| cx.notify()).detach();
        Self { prompt }
    }

    fn card(
        &self,
        kind: Option<Kind>,
        image: &str,
        color: u32,
        title: &'static str,
        detail: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(title)
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .w(px(200.))
            .p_5()
            .rounded_lg()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .child(icon(image, 40., color))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::MUTED))
                    .child(detail),
            )
            .map(|card| match kind {
                Some(kind) => card
                    .cursor_pointer()
                    .hover(move |s| s.border_color(rgb(color)).shadow_md())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(Start {
                            kind,
                            request: None,
                        })
                    })),
                None => card.opacity(0.55),
            })
    }

    fn ask(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let focused = self.prompt.focus_handle(cx).is_focused(window);
        let can_send = !self.prompt.read(cx).is_empty();
        div()
            .flex()
            .items_end()
            .gap_2()
            .w(px(632.))
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(rgb(if focused { theme::FOCUS } else { theme::BORDER }))
            .bg(rgb(theme::SURFACE))
            .child(div().flex_1().min_w_0().child(self.prompt.clone()))
            .child(
                div()
                    .id("start")
                    .p_1()
                    .rounded_md()
                    .when(can_send, |d| {
                        d.bg(rgb(theme::FOCUS))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.prompt.update(cx, |p, cx| p.submit(cx))
                            }))
                    })
                    .child(icon(
                        "send-horizontal",
                        16.,
                        if can_send {
                            theme::SURFACE
                        } else {
                            theme::MUTED
                        },
                    )),
            )
    }
}

impl Render for Home {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cards = div()
            .flex()
            .gap_4()
            .child(self.card(
                Some(Kind::Word),
                "file-text",
                theme::WORD,
                "Document",
                "Letters, reports, notes",
                cx,
            ))
            .child(self.card(
                Some(Kind::Excel),
                "sheet",
                theme::EXCEL,
                "Spreadsheet",
                "Budgets, lists, formulas",
                cx,
            ))
            .child(self.card(
                None,
                "folder-open",
                theme::MUTED,
                "Open a file",
                "Coming later",
                cx,
            ));
        div()
            .id("home")
            .size_full()
            .overflow_y_scroll()
            .bg(rgb(theme::PANEL))
            .flex()
            .flex_col()
            .items_center()
            .gap_5()
            .pt(px(48.))
            .pb_8()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(img(LOGO).size(px(56.)))
                    .child(
                        div()
                            .text_size(px(34.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Nexis"),
                    ),
            )
            .child(
                div()
                    .text_size(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("What do you want to work on?"),
            )
            .child(self.ask(window, cx))
            .child(cards)
            .child(
                div()
                    .w(px(632.))
                    .pt_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Recent"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_color(rgb(theme::MUTED))
                            .child(icon("history", 14., theme::MUTED))
                            .child("Files you open will be listed here."),
                    ),
            )
    }
}

/// Until the AI chooses, a request that names a spreadsheet opens one.
fn kind_for(request: &str) -> Kind {
    const SHEET: [&str; 7] = [
        "spreadsheet",
        "excel",
        "xlsx",
        "sheet",
        "budget",
        "formula",
        "invoice",
    ];
    let request = request.to_lowercase();
    if SHEET.iter().any(|word| request.contains(word)) {
        Kind::Excel
    } else {
        Kind::Word
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_picks_the_editor() {
        assert!(kind_for("A monthly BUDGET please") == Kind::Excel);
        assert!(kind_for("make an Excel file of my stock") == Kind::Excel);
        assert!(kind_for("write a letter to my landlord") == Kind::Word);
        assert!(kind_for("नमस्ते") == Kind::Word);
    }
}
