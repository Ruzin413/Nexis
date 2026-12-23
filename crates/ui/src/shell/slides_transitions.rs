//! The Transitions tab.

use gpui::{img, prelude::*};

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Field, Group, Small};
use super::slides::{TIMES, WAITS, seconds};
use super::slides_gallery::{Tile, boxes, frame, gallery};
use crate::actions::{SlideChangeCommand as D, SlideChangeState, SlideCommand as C, SlideSound};

/// None at all, and every one offered.
fn kinds(shell: &Shell) -> Vec<Tile> {
    let state = &shell.slide_ribbon.state.change;
    let mut none = Tile::new("None", || boxes(&[]), C::Change(D::None));
    (none.on, none.help) = (!state.any, "The next slide is just there.");
    let mut group = "";
    let tiles = state.offered.iter().enumerate().map(|(i, o)| {
        let look = move || {
            let image = o.picture.clone().map(|p| img(p).size_full());
            frame().children(image).into_any_element()
        };
        let mut t = Tile::new(o.name, look, C::Change(D::Kind(i)));
        (t.on, t.help) = (state.at.is_some_and(|at| at.0 == i), o.help);
        t.heading = (o.group != group).then_some(o.group);
        group = o.group;
        t
    });
    std::iter::once(none).chain(tiles).collect()
}

/// The ways the slide's transition can go.
fn options(shell: &Shell) -> Choices {
    let state = &shell.slide_ribbon.state.change;
    let names = state.at.map(|(i, now)| (&state.offered[i].options, now));
    let entries = names.into_iter().flat_map(|(names, now)| {
        names
            .iter()
            .enumerate()
            .map(move |(i, name)| Entry::new(*name).on(i == now).does(C::Change(D::Option(i))))
    });
    Choices::new(entries)
}

/// The sound that plays while the slide comes.
fn sound_field(now: &SlideChangeState) -> Field {
    let text = format!("Sound  {}", now.sound_name);
    Field::new("transition-sound", "Sound", text, 160.)
        .letters("U")
        .help("A sound that plays while the slide takes its place.")
        .drop(|shell, _| {
            let now = &shell.slide_ribbon.state.change;
            let one = |name: &str, sound| {
                Entry::new(name.to_string())
                    .on(now.sound == sound)
                    .does(C::Change(D::Sound(sound)))
            };
            let first = [
                one("No Sound", SlideSound::None),
                one("Stop Previous Sound", SlideSound::Stop),
                Entry::line(),
            ];
            let all = now.sounds.iter().enumerate();
            let all = all.map(|(i, name)| one(name, SlideSound::Offered(i)));
            let plays = !matches!(now.sound, SlideSound::None | SlideSound::Stop);
            let last = [
                Entry::line(),
                one("Other Sound…", SlideSound::File),
                Entry::new("Loop Until Next Sound")
                    .on(now.repeat)
                    .enabled(plays)
                    .does(C::Change(D::Repeat(!now.repeat))),
            ];
            Choices::new(first.into_iter().chain(all).chain(last))
        })
}

impl Shell {
    pub(super) fn slide_transition_groups(&self) -> Vec<Group> {
        let s = &self.slide_ribbon.state;
        let any = s.change.any;
        let several = |(i, _): (usize, usize)| s.change.offered[i].options.len() > 1;
        let kinds = gallery(
            Group::new("transitions", "Transition to This Slide", "presentation"),
            "transition",
            kinds,
            Button::new("transition-list", "presentation", "All Transitions")
                .letters("K")
                .help("How this slide takes the place of the one before."),
        )
        .item(
            Button::new("transition-from", "arrow-right", "Effect Options")
                .big()
                .letters("O")
                .help("Where this transition comes from, its shape or how it goes.")
                .enabled(s.change.at.is_some_and(several))
                .drop(|shell, _| options(shell)),
        )
        .item(
            Button::new("transition-preview", "play", "Preview")
                .big()
                .letters("P")
                .help("Shows the transition once on the slide.")
                .enabled(any)
                .does(C::Change(D::Preview)),
        );
        let after = match s.after {
            Some(ms) => seconds(ms),
            None => "Never".to_string(),
        };
        let duration = Field::new(
            "transition-time",
            "Duration",
            format!("Duration  {}", seconds(s.transition_time)),
            120.,
        )
        .letters("E")
        .help("How long the transition takes.")
        .enabled(any)
        .drop(|shell, _| {
            let now = shell.slide_ribbon.state.transition_time;
            Choices::new(TIMES.iter().map(|ms| {
                Entry::new(seconds(*ms))
                    .on(now == *ms)
                    .does(C::TransitionTime(*ms))
            }))
        });
        let advance = Field::new("advance-after", "After", format!("After  {after}"), 120.)
            .letters("F")
            .help("The show goes on by itself after this time.")
            .drop(|shell, _| {
                let now = shell.slide_ribbon.state.after;
                let never = Entry::new("Never").on(now.is_none());
                let never = never.does(C::AdvanceAfter(None));
                let times = WAITS.iter().map(|s| {
                    let ms = s * 1000;
                    Entry::new(seconds(ms))
                        .on(now == Some(ms))
                        .does(C::AdvanceAfter(Some(ms)))
                });
                Choices::new(std::iter::once(never).chain(times))
            });
        let click = Button::new("advance-click", "check", "On Mouse Click")
            .letters("M")
            .help("A click, a key or the wheel shows the next slide.")
            .on(s.on_click)
            .does(C::AdvanceOnClick(!s.on_click));
        let timing = Group::new("transition-timing", "Timing", "clock")
            .rows([
                vec![Small::from(sound_field(&s.change))],
                vec![Small::from(duration)],
                vec![Small::from(advance)],
            ])
            .item(click)
            .item(
                Button::new("transition-all", "copy-plus", "Apply To All")
                    .letters("L")
                    .help("This transition and its timing for every slide.")
                    .does(C::TransitionToAll),
            );
        vec![kinds, timing]
    }
}
