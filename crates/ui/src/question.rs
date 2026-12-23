//! Questions with buttons, for systems that have no box of their own for
//! them, as Linux: "Save changes?". Enter takes the marked button, Escape is
//! the one to cancel.

use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton,
    PromptButton, PromptResponse, SharedString, Window, div, prelude::*, px,
};

use crate::controls::small_button;
use crate::theme::{self, rgb};

/// From now on the windows ask with these.
pub fn use_own(cx: &mut App) {
    cx.set_prompt_builder(|_, title, detail, buttons, handle, window, cx| {
        let question = cx.new(|cx| Question {
            title: title.to_owned().into(),
            detail: detail.map(|d| d.to_owned().into()),
            buttons: buttons.to_vec(),
            marked: 0,
            focus: cx.focus_handle(),
        });
        handle.with_view(question, window, cx)
    });
}

struct Question {
    title: SharedString,
    detail: Option<SharedString>,
    buttons: Vec<PromptButton>,
    /// The button that Enter presses.
    marked: usize,
    focus: FocusHandle,
}

/// What a key does to a question.
#[derive(Debug, PartialEq)]
enum Does {
    Mark(usize),
    Answer(usize),
}

fn does(key: &str, back: bool, marked: usize, buttons: &[PromptButton]) -> Option<Does> {
    let count = buttons.len().max(1);
    Some(match key {
        "enter" | "space" => Does::Answer(marked),
        "escape" => Does::Answer(match buttons {
            // One button only says that it was read.
            [_] => 0,
            _ => buttons.iter().position(PromptButton::is_cancel)?,
        }),
        "tab" if back => Does::Mark((marked + count - 1) % count),
        "left" => Does::Mark((marked + count - 1) % count),
        "tab" | "right" => Does::Mark((marked + 1) % count),
        _ => return None,
    })
}

impl Question {
    fn on_key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keys = &e.keystroke;
        // Nothing behind the question hears of it.
        cx.stop_propagation();
        if keys.modifiers.control || keys.modifiers.alt || keys.modifiers.platform {
            return;
        }
        match does(&keys.key, keys.modifiers.shift, self.marked, &self.buttons) {
            Some(Does::Mark(i)) => {
                self.marked = i;
                cx.notify();
            }
            Some(Does::Answer(i)) => cx.emit(PromptResponse(i)),
            None => {}
        }
    }
}

impl EventEmitter<PromptResponse> for Question {}

impl Focusable for Question {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Question {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let room = window.viewport_size();
        let buttons = self.buttons.iter().enumerate().map(|(i, b)| {
            small_button(("answer", i), b.label().clone(), i == self.marked)
                .px_4()
                .py_1()
                .text_size(px(13.))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(PromptResponse(i))))
        });
        let box_ = div()
            .w(px(440.).min(room.width - px(40.)))
            .flex()
            .flex_col()
            .gap_3()
            .p_5()
            .rounded_lg()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .shadow_lg()
            .child(
                div()
                    .w_full()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title.clone()),
            )
            .children(self.detail.clone().map(|text| {
                div()
                    .id("detail")
                    .w_full()
                    .max_h(room.height * 0.6)
                    .overflow_y_scroll()
                    .child(text)
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .children(buttons),
            );
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            // The keyboard stays with the question.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .occlude()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .font_family("Segoe UI")
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .bg(gpui::black().opacity(0.3))
            .child(box_)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_answer_and_mark() {
        let three = ["Save", "Don't Save", "Cancel"].map(PromptButton::from);
        let key = |key, back, marked| does(key, back, marked, &three);
        assert_eq!(key("enter", false, 1), Some(Does::Answer(1)));
        assert_eq!(key("escape", false, 0), Some(Does::Answer(2)));
        assert_eq!(key("tab", false, 2), Some(Does::Mark(0)));
        assert_eq!(key("tab", true, 0), Some(Does::Mark(2)));
        assert_eq!(key("left", false, 1), Some(Does::Mark(0)));
        assert_eq!(key("a", false, 0), None);
        let one = [PromptButton::from("OK")];
        assert_eq!(does("escape", false, 0, &one), Some(Does::Answer(0)));
        // Without a button to cancel Escape must not choose one.
        let two = ["Keep", "Delete"].map(PromptButton::from);
        assert_eq!(does("escape", false, 0, &two), None);
    }
}
