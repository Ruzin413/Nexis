//! The Slide Show tab.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Group};
use crate::actions::{SlideCommand as C, SlideShowCommand as S};

/// The custom shows to show, change and delete.
fn customs(shell: &Shell) -> Choices {
    let shows = &shell.slide_ribbon.state.show.shows;
    let names = |does: fn(u32) -> S, word: &'static str| {
        let all = shows.iter().map(move |(id, name)| {
            Entry::new(format!("{word}{name}")).does(C::SlideShow(does(*id)))
        });
        all.collect::<Vec<_>>()
    };
    let mut all = names(S::Custom, "");
    if !all.is_empty() {
        all.push(Entry::line());
    }
    all.push(Entry::new("New Custom Show…").does(C::SlideShow(S::NewCustom)));
    all.extend(names(S::EditCustom, "Change "));
    all.extend(names(S::DeleteCustom, "Delete "));
    Choices::new(all)
}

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
            )
            .item(
                Button::new("show-custom", "list", "Custom Show")
                    .big()
                    .letters("M")
                    .help("Show only some slides, in an order of your own.")
                    .drop(|shell, _| customs(shell)),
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
                Button::new("show-options", "settings", "Set Up Show")
                    .big()
                    .letters("S")
                    .help("Which slides are shown, on the whole screen or in a window, and more.")
                    .does(C::SlideShow(S::SetUp)),
            )
            .item(
                Button::new("show-rehearse", "clock", "Rehearse Timings")
                    .big()
                    .letters("R")
                    .help("Practice the show with a clock and keep how long each slide took.")
                    .does(C::SlideShow(S::Rehearse)),
            )
            .items([
                Button::new("show-timings", "check", "Use Timings")
                    .letters("T")
                    .help("Go on by itself after the time a slide has.")
                    .on(s.show.timings)
                    .does(C::SlideShow(S::UseTimings(!s.show.timings))),
                Button::new("show-again", "check", "Loop until Esc")
                    .letters("L")
                    .help("Begin again after the last slide.")
                    .on(s.show.again)
                    .does(C::SlideShow(S::Again(!s.show.again))),
                Button::new("show-clear", "clock", "Clear Timings")
                    .letters("X")
                    .help("Take the times of all slides away.")
                    .enabled(s.show.timed)
                    .does(C::SlideShow(S::ClearTimings)),
            ])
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
