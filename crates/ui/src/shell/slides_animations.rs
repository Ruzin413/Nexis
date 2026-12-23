//! The Animations tab.

use gpui::{img, prelude::*};

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Field, Group, Small};
use super::slides::{STARTS, TIMES, seconds};
use super::slides_gallery::{Tile, frame, gallery};
use crate::actions::{EffectStart, SlideCommand as C, SlideEffectCommand as E};

/// Milliseconds to wait.
const DELAYS: [u32; 9] = [0, 250, 500, 750, 1000, 1500, 2000, 3000, 5000];
const REPEATS: [u32; 6] = [1, 2, 3, 4, 5, 10];

fn tiles(shell: &Shell, does: fn(usize) -> E) -> Vec<Tile> {
    let s = &shell.slide_ribbon.state;
    let mut group = "";
    let one = |(i, o): (usize, &'static crate::actions::OfferedEffect)| {
        let look = move || {
            let image = o.picture.clone().map(|p| img(p).size_full());
            frame().children(image).into_any_element()
        };
        let mut t = Tile::new(o.name, look, C::Effect(does(i)));
        t.enabled = s.shape_selected;
        t.help = "For the selected shapes in the slide show.";
        t.heading = (o.group != group).then_some(o.group);
        group = o.group;
        t
    };
    s.effect.offered.iter().enumerate().map(one).collect()
}

fn effects(shell: &Shell) -> Vec<Tile> {
    let now = shell.slide_ribbon.state.effect.at;
    let mut all = tiles(shell, E::Choose);
    if let Some((i, _)) = now
        && let Some(t) = all.get_mut(i)
    {
        t.on = true;
    }
    all
}

fn options(shell: &Shell) -> Choices {
    let state = &shell.slide_ribbon.state.effect;
    let names = state.at.map(|(i, now)| (&state.offered[i].options, now));
    let entries = names.into_iter().flat_map(|(names, now)| {
        names
            .iter()
            .enumerate()
            .map(move |(i, name)| Entry::new(*name).on(i == now).does(C::Effect(E::Option(i))))
    });
    Choices::new(entries)
}

/// The shapes whose click may play the effect.
fn triggers(shell: &Shell) -> Choices {
    let e = &shell.slide_ribbon.state.effect;
    let shapes = e.shapes.iter().map(|(id, name)| {
        let name = format!("On a Click of {name}");
        Entry::new(name)
            .on(e.trigger == Some(*id))
            .does(C::Effect(E::Trigger(Some(*id))))
    });
    let none = Entry::new("In Turn With the Others")
        .on(e.trigger.is_none())
        .does(C::Effect(E::Trigger(None)));
    Choices::new([none, Entry::line()].into_iter().chain(shapes))
}

impl Shell {
    pub(super) fn slide_animation_groups(&self) -> Vec<Group> {
        let s = &self.slide_ribbon.state;
        let e = &s.effect;
        let animated = s.animation.is_some();
        let several = |(i, _): (usize, usize)| e.offered[i].options.len() > 1;
        let play = Group::new("animation-preview", "Preview", "play").item(
            Button::new("animation-play", "play", "Preview")
                .big()
                .letters("P")
                .help("Plays the effects of this slide here.")
                .enabled(e.any)
                .does(C::Effect(E::Preview)),
        );
        let effects = gallery(
            Group::new("animation", "Animation", "sparkles"),
            "animation",
            effects,
            Button::new("animation-list", "sparkles", "All Animations")
                .letters("A")
                .help("How the selected shapes come, go and move in the slide show."),
        )
        .item(
            Button::new("animation-options", "arrow-right", "Effect Options")
                .big()
                .letters("O")
                .help("Where this effect comes from, its shape or how it goes.")
                .enabled(e.at.is_some_and(several))
                .drop(|shell, _| options(shell)),
        );
        let (start, time) = s.animation.unwrap_or((EffectStart::OnClick, 500));
        let start = STARTS.iter().find(|x| x.0 == start).map_or("", |x| x.1);
        let start = Field::new("animation-start", "Start", format!("Start  {start}"), 150.)
            .letters("T")
            .help("What the effect waits for.")
            .enabled(animated)
            .drop(|shell, _| {
                let now = shell.slide_ribbon.state.animation.map(|a| a.0);
                Choices::new(STARTS.iter().map(|(start, name)| {
                    Entry::new(*name)
                        .on(now == Some(*start))
                        .does(C::AnimationStart(*start))
                }))
            });
        let duration = Field::new(
            "animation-time",
            "Duration",
            format!("Duration  {}", seconds(time)),
            150.,
        )
        .letters("U")
        .help("How long the effect takes.")
        // What only appears takes none.
        .enabled(animated && time > 0)
        .drop(|shell, _| {
            let now = shell.slide_ribbon.state.animation.map(|a| a.1);
            Choices::new(TIMES.iter().map(|ms| {
                Entry::new(seconds(*ms))
                    .on(now == Some(*ms))
                    .does(C::AnimationTime(*ms))
            }))
        });
        let delay = format!("Delay  {}", seconds(e.delay));
        let delay = Field::new("animation-delay", "Delay", delay, 150.)
            .letters("D")
            .help("How long the effect waits before it starts.")
            .enabled(animated)
            .drop(|shell, _| {
                let now = shell.slide_ribbon.state.effect.delay;
                Choices::new(DELAYS.iter().map(|ms| {
                    Entry::new(seconds(*ms))
                        .on(now == *ms)
                        .does(C::Effect(E::Delay(*ms)))
                }))
            });
        let times = match e.repeat {
            Some(1.0) => "Once".to_string(),
            Some(n) => format!("{n} times"),
            None => "Always".into(),
        };
        let repeat = Field::new(
            "animation-repeat",
            "Repeat",
            format!("Repeat  {times}"),
            130.,
        )
        .letters("I")
        .help("How often the effect plays, and whether it goes back again.")
        .enabled(animated && time > 0)
        .drop(|shell, _| {
            let now = &shell.slide_ribbon.state.effect;
            let times = REPEATS.iter().map(|n| {
                let name = match n {
                    1 => "Once".to_string(),
                    n => format!("{n} times"),
                };
                Entry::new(name)
                    .on(now.repeat == Some(*n as f32))
                    .does(C::Effect(E::Repeat(Some(*n))))
            });
            let always = Entry::new("Until the slide goes on")
                .on(now.repeat.is_none())
                .does(C::Effect(E::Repeat(None)));
            let back = Entry::new("Back Again Every Time")
                .on(now.back)
                .does(C::Effect(E::Back(!now.back)));
            Choices::new(times.chain([always, Entry::line(), back]))
        });
        let timing = Group::new("animation-timing", "Timing", "clock")
            .rows([
                vec![Small::from(start), Small::from(delay)],
                vec![Small::from(duration), Small::from(repeat)],
            ])
            .items([
                Button::new("animation-earlier", "arrow-up", "Move Earlier")
                    .letters("E")
                    .help("The effect plays before the one above it in the list.")
                    .enabled(animated)
                    .does(C::Effect(E::Earlier)),
                Button::new("animation-later", "arrow-down", "Move Later")
                    .letters("L")
                    .help("The effect plays after the one below it in the list.")
                    .enabled(animated)
                    .does(C::Effect(E::Later)),
            ]);
        let more = Group::new("animation-more", "Advanced Animation", "panel-right")
            .item(
                Button::new("animation-add", "plus", "Add Animation")
                    .big()
                    .letters("J")
                    .help("One more effect for shapes that have one already.")
                    .enabled(s.shape_selected)
                    .drop(|shell, _| super::slides_gallery::list(tiles(shell, E::Add))),
            )
            .items([
                Button::new("animation-trigger", "mouse-pointer", "Trigger")
                    .letters("G")
                    .help("The effect waits for a click on a shape of the slide.")
                    .enabled(animated)
                    .on(e.trigger.is_some())
                    .drop(|shell, _| triggers(shell)),
                Button::new("animation-pane", "panel-right", "Animation Pane")
                    .letters("C")
                    .help("All effects of the slide in their order, beside it.")
                    .on(s.animation_pane)
                    .does(C::ToggleAnimationPane),
                Button::new("animation-painter", "paintbrush", "Animation Painter")
                    .letters("Y")
                    .help("Take the effects of this shape and click another to give them to it.")
                    .enabled(animated || e.painting)
                    .on(e.painting)
                    .does(C::Effect(E::Painter)),
                Button::new("animation-remove", "trash-2", "Remove")
                    .letters("R")
                    .help("Take all effects off the selected shapes.")
                    .enabled(animated)
                    .does(C::RemoveAnimation),
            ]);
        vec![play, effects, more, timing]
    }
}
