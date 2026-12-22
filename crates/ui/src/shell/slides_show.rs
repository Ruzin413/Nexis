//! The Slide Show tab.

use super::Shell;
use super::ribbon::{Button, Group};
use crate::actions::SlideCommand as C;

impl Shell {
    pub(super) fn slide_show_groups(&self) -> Vec<Group> {
        let s = &self.slide_ribbon.state;
        let start = Group::new("show-start", "Start Slide Show", "play")
            .item(
                Button::new("show-first", "presentation", "From Beginning")
                    .big()
                    .keys("F5")
                    .letters("B")
                    .help("Show the slides on the whole screen, from the first one.")
                    .does(C::Show {
                        from_current: false,
                    }),
            )
            .item(
                Button::new("show-current", "play", "From This Slide")
                    .big()
                    .keys("Shift+F5")
                    .letters("C")
                    .help("Show the slides on the whole screen, from the one you are at.")
                    .does(C::Show { from_current: true }),
            );
        let set_up = Group::new("show-set-up", "Set Up", "settings")
            .item(
                Button::new("show-hide", "eye-off", "Hide Slide")
                    .big()
                    .letters("H")
                    .help("Leave this slide out of the slide show, or put it back.")
                    .on(s.hidden)
                    .does(C::Hide),
            )
            .item(
                Button::new("show-presenter", "check", "Presenter View")
                    .letters("P")
                    .help("Notes, the next slide and a clock for you while the others see the slides.")
                    .on(s.presenter)
                    .does(C::TogglePresenter),
            );
        vec![start, set_up]
    }
}
