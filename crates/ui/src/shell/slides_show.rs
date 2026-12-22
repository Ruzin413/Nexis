//! The Slide Show tab.

use gpui::{Context, Div, div, prelude::*};

use super::{Shell, column, group};
use crate::actions::{SlideCommand};

impl Shell {
    pub(super) fn slide_show_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        use SlideCommand as C;
        let s = self.slide_ribbon.state.clone();
        let button = |id, name: &str, label, on, command, cx: &mut Context<Self>| {
            self.slide_button(id, name, label, (true, on), command, cx)
        };
        let play = |id, label, from_current, cx: &mut Context<Self>| {
            button(id, "play", label, false, C::Show { from_current }, cx)
        };
        let start = div()
            .flex()
            .gap_1()
            .child(
                column()
                    .gap_0p5()
                    .child(play("show-start", "From Beginning", false, cx))
                    .child(play("show-start-current", "From This Slide", true, cx)),
            );
        let set_up = column()
            .gap_0p5()
            .child(button(
                "show-hide",
                "eye-off",
                "Hide Slide",
                false,
                C::Hide,
                cx,
            ))
            .child(button(
                "show-presenter",
                "presentation",
                "Presenter View",
                s.presenter,
                C::TogglePresenter,
                cx,
            ));
        bar.child(group("Start Slide Show", start))
            .child(group("Set Up", set_up))
    }
}
