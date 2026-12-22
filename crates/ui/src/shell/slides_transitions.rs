//! The Transitions tab.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Field, Group, Small};
use super::slides::{SIDES, TIMES, WAITS, seconds};
use super::slides_gallery::{Tile, boxes, gallery};
use crate::actions::{Side, SlideCommand as C, SlideTransition as T};
use crate::theme;

const OLD: u32 = theme::BORDER;
const NEW: u32 = theme::POWERPOINT;

/// Half of a picture for the slide that comes from `side`, the other half
/// for the one that goes, and `gap` between them.
fn halves(side: Side, gap: f32) -> [([f32; 4], u32); 2] {
    let half = 0.5 - gap / 2.;
    let far = 0.5 + gap / 2.;
    let (left, right) = ([0., 0., half, 1.], [far, 0., half, 1.]);
    let (top, bottom) = ([0., 0., 1., half], [0., far, 1., half]);
    let (new, old) = match side {
        Side::Left => (left, right),
        Side::Right => (right, left),
        Side::Top => (top, bottom),
        Side::Bottom => (bottom, top),
    };
    [(new, NEW), (old, OLD)]
}

/// The kinds; those with a direction come from the one chosen last.
fn kinds(shell: &Shell) -> Vec<Tile> {
    let now = shell.slide_ribbon.state.transition;
    let (push, wipe) = (
        match now {
            T::Push(side) => side,
            _ => Side::Bottom,
        },
        match now {
            T::Wipe(side) => side,
            _ => Side::Right,
        },
    );
    let tile = |name: &'static str, help, kind: T, picture: Vec<([f32; 4], u32)>| {
        let mut t = Tile::new(name, move || boxes(&picture), C::Transition(kind));
        (t.on, t.help) = (now == kind, help);
        t
    };
    let whole = [0., 0., 1., 1.];
    // Blends from one to the other in steps.
    let fade = (0..8).map(|i| {
        let left = i as f32 / 8.;
        ([left, 0., (8 - i) as f32 / 40., 1.], OLD)
    });
    vec![
        tile("None", "The next slide is just there.", T::None, vec![]),
        tile(
            "Fade",
            "The slide appears slowly over the one before.",
            T::Fade,
            [(whole, NEW)].into_iter().chain(fade).collect(),
        ),
        tile(
            "Through Black",
            "The screen gets black in between.",
            T::FadeThroughBlack,
            vec![
                ([0., 0., 0.34, 1.], OLD),
                ([0.34, 0., 0.32, 1.], theme::TEXT),
                ([0.66, 0., 0.34, 1.], NEW),
            ],
        ),
        tile(
            "Push",
            "The slide pushes the one before off the screen.",
            T::Push(push),
            halves(push, 0.1).to_vec(),
        ),
        tile(
            "Wipe",
            "The slide is uncovered from one side to the other.",
            T::Wipe(wipe),
            halves(wipe, 0.).to_vec(),
        ),
    ]
}

/// Where the slide comes from, for the kinds that can choose.
fn directions(shell: &Shell) -> Choices {
    let now = shell.slide_ribbon.state.transition;
    let with = |side| match now {
        T::Push(_) => T::Push(side),
        _ => T::Wipe(side),
    };
    Choices::new(SIDES.iter().map(|(side, name)| {
        Entry::new(format!("From the {name}"))
            .on(now == with(*side))
            .does(C::Transition(with(*side)))
    }))
}

impl Shell {
    pub(super) fn slide_transition_groups(&self) -> Vec<Group> {
        let s = &self.slide_ribbon.state;
        let any = s.transition != T::None;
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
                .help("The side the slide comes from.")
                .enabled(matches!(s.transition, T::Push(_) | T::Wipe(_)))
                .drop(|shell, _| directions(shell)),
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
            .rows([vec![Small::from(duration)], vec![Small::from(advance)]])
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
