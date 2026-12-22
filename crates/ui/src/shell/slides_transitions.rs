//! The Transitions tab.

use gpui::{Context, Div, div, prelude::*};

use super::slides::{SlideMenu, seconds};
use super::{Shell, column, group};
use crate::actions::{SlideCommand, SlideTransition};

impl Shell {
    pub(super) fn transitions_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        use SlideCommand as C;
        use SlideTransition as T;
        let s = self.slide_ribbon.state.clone();
        let button = |id, name: &str, label, t, cx: &mut Context<Self>| {
            self.slide_button(
                id,
                name,
                label,
                (true, s.transition == t),
                C::Transition(t),
                cx,
            )
        };
        let side = |chosen: bool, name: &str| {
            if chosen {
                format!("{name} \u{2713}")
            } else {
                name.to_string()
            }
        };
        let kinds = div()
            .flex()
            .gap_1()
            .child(
                column()
                    .gap_0p5()
                    .child(button("transition-none", "x", "None", T::None, cx))
                    .child(button("transition-fade", "circle", "Fade", T::Fade, cx)),
            )
            .child(
                column()
                    .gap_0p5()
                    .child(button(
                        "transition-black",
                        "square",
                        "Fade Through Black",
                        T::FadeThroughBlack,
                        cx,
                    ))
                    .child(self.slide_menu(
                        "transition-push",
                        "panel-right",
                        side(matches!(s.transition, T::Push(_)), "Push"),
                        SlideMenu::Push,
                        cx,
                    )),
            )
            .child(self.slide_menu(
                "transition-wipe",
                "paintbrush",
                side(matches!(s.transition, T::Wipe(_)), "Wipe"),
                SlideMenu::Wipe,
                cx,
            ));
        let after = match s.after {
            Some(ms) => format!("After {}", seconds(ms)),
            None => "By itself: no".to_string(),
        };
        let timing = div()
            .flex()
            .gap_1()
            .child(
                column()
                    .gap_0p5()
                    .child(self.slide_menu(
                        "transition-time",
                        "history",
                        format!("Duration {}", seconds(s.transition_time)),
                        SlideMenu::TransitionTime,
                        cx,
                    ))
                    .child(self.slide_button(
                        "transition-all",
                        "layout-template",
                        "Apply To All",
                        (true, false),
                        C::TransitionToAll,
                        cx,
                    )),
            )
            .child(
                column()
                    .gap_0p5()
                    .child(self.slide_button(
                        "advance-click",
                        if s.on_click { "check" } else { "square" },
                        "On Mouse Click",
                        (true, s.on_click),
                        C::AdvanceOnClick(!s.on_click),
                        cx,
                    ))
                    .child(self.slide_menu(
                        "advance-after",
                        "history",
                        after,
                        SlideMenu::After,
                        cx,
                    )),
            );
        bar.child(group("Transition to This Slide", kinds))
            .child(group("Timing", timing))
    }
}
