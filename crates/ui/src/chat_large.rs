//! A picture of the chat, large over the window.

use gpui::{
    AnyElement, ClickEvent, Context, FocusHandle, Focusable, KeyDownEvent, ObjectFit, SharedString,
    Window, div, img, prelude::*, px,
};

use crate::chat::{Chat, Drawing, Entry};
use crate::controls::icon_button;
use crate::names::Named;
use crate::theme::{self, rgb};

/// The picture that is looked at.
pub(crate) struct Large {
    /// Its place in the conversation.
    at: usize,
    focus: FocusHandle,
}

fn picture(e: &Entry) -> Option<&Drawing> {
    match e {
        Entry::Card(c) => c.picture.as_ref(),
        Entry::Drawing(d) => Some(d),
        _ => None,
    }
}

/// The places of all pictures of the same answer as the one at `at`.
fn of_answer(entries: &[Entry], at: usize) -> Vec<usize> {
    let ends = |e: &Entry| matches!(e, Entry::User(_));
    let at = at.min(entries.len());
    let start = entries[..at].iter().rposition(ends).map_or(0, |i| i + 1);
    let answer = entries.iter().enumerate().skip(start);
    let answer = answer.take_while(|(_, e)| !ends(e));
    let some = answer.filter(|(_, e)| picture(e).is_some());
    some.map(|(i, _)| i).collect()
}

/// As large as there is room, but not so large that it gets blurred.
fn fitted(size: (u32, u32), room: (f32, f32)) -> (f32, f32) {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let scale = (room.0 / w).min(room.1 / h).min(2.);
    (w * scale, h * scale)
}

impl Chat {
    pub(crate) fn open_large(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.large = Some(Large { at, focus });
        cx.notify();
    }

    fn close_large(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.large = None;
        window.focus(&self.prompt.focus_handle(cx), cx);
        cx.notify();
    }

    fn turn_large(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(large) = &mut self.large else { return };
        let all = of_answer(&self.state.entries, large.at);
        let Some(i) = all.iter().position(|a| *a == large.at) else {
            return;
        };
        let i = match on {
            true => i + 1,
            false => i + all.len() - 1,
        };
        large.at = all[i % all.len()];
        cx.notify();
    }

    pub(crate) fn large_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let large = self.large.as_ref()?;
        let shown = picture(self.state.entries.get(large.at)?)?;
        let all = of_answer(&self.state.entries, large.at);
        let i = all.iter().position(|a| *a == large.at)?;
        let room = window.viewport_size();
        let room = (f32::from(room.width) - 160., f32::from(room.height) - 120.);
        let (w, h) = fitted(shown.size, (room.0.max(100.), room.1.max(100.)));
        let several = all.len() > 1;
        let turn = |id: &'static str, sign: &'static str, on: bool| {
            let button =
                icon_button(id, sign).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.turn_large(on, cx);
                }));
            div().rounded_md().bg(rgb(theme::SURFACE)).child(button)
        };
        let back = several.then(|| turn("picture-before", "chevron-left", false));
        let on = several.then(|| turn("picture-after", "chevron-right", true));
        let words = match several {
            true => format!("{} of {} \u{b7} Click or Esc closes it", i + 1, all.len()),
            false => "Click or Esc closes it".to_owned(),
        };
        let card = div()
            .id("large-picture")
            .named("Close the picture")
            .track_focus(&large.focus)
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .bg(gpui::rgba(0x0000_0099))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                match e.keystroke.key.as_str() {
                    "escape" | "enter" | "space" => this.close_large(window, cx),
                    "left" | "up" => this.turn_large(false, cx),
                    "right" | "down" => this.turn_large(true, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .on_click(cx.listener(|this, _, window, cx| this.close_large(window, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .children(back)
                    .child(
                        div().w(px(w)).h(px(h)).bg(rgb(theme::SURFACE)).child(
                            img(shown.image.clone())
                                .size_full()
                                .object_fit(ObjectFit::Contain),
                        ),
                    )
                    .children(on),
            )
            .child(
                div()
                    .px_2()
                    .rounded_md()
                    .bg(rgb(theme::SURFACE))
                    .text_size(px(12.))
                    .text_color(rgb(theme::TEXT))
                    .child(SharedString::from(words)),
            );
        Some(crate::dialog::over_window(card, window))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{Image, ImageFormat};

    use super::*;

    #[test]
    fn the_pictures_of_one_answer_belong_together() {
        let drawn = || {
            Entry::Drawing(Drawing {
                image: Arc::new(Image::from_bytes(ImageFormat::Png, Vec::new())),
                size: (4, 3),
            })
        };
        let said = || Entry::User("x".into());
        let note = || Entry::Note("x".into());
        let all = [said(), drawn(), said(), drawn(), note(), drawn(), said()];
        assert_eq!(of_answer(&all, 1), [1]);
        assert_eq!(of_answer(&all, 3), [3, 5]);
        assert_eq!(of_answer(&all, 5), [3, 5]);
        assert_eq!(of_answer(&all, 99), Vec::<usize>::new());
    }

    #[test]
    fn a_large_picture_fits_into_the_window() {
        assert_eq!(fitted((1600, 900), (800., 800.)), (800., 450.));
        assert_eq!(fitted((900, 1600), (800., 800.)), (450., 800.));
        // A small one is not blown up without end.
        assert_eq!(fitted((100, 50), (800., 800.)), (200., 100.));
    }
}
