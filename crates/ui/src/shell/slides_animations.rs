//! The Animations tab.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Field, Group, Small};
use super::slides::{SIDES, STARTS, TIMES, seconds};
use super::slides_gallery::{Tile, boxes, gallery};
use crate::actions::{EffectStart, ShapeEffect as E, Side, SlideCommand as C};
use crate::theme;

/// A shape that comes from `side`, with where it was behind it.
fn flies(side: Side, color: u32) -> Vec<([f32; 4], u32)> {
    let (dx, dy) = match side {
        Side::Left => (-0.14, 0.),
        Side::Right => (0.14, 0.),
        Side::Top => (0., -0.2),
        Side::Bottom => (0., 0.2),
    };
    let at = |n: f32| [0.36 + dx * n, 0.3 + dy * n, 0.28, 0.4];
    vec![
        (at(2.), theme::HOVER),
        (at(1.), theme::BORDER),
        (at(0.), color),
    ]
}

fn effects(shell: &Shell) -> Vec<Tile> {
    let can = shell.slide_ribbon.state.shape_selected;
    let middle = [0.36, 0.3, 0.28, 0.4];
    let mut all = Vec::new();
    for (exit, color, heading) in [
        (false, theme::EXCEL, "Entrance"),
        (true, theme::WORD, "Exit"),
    ] {
        let (appear, fade, fly, to) = match exit {
            false => ("Appear", "Fade In", "Fly In", "from"),
            true => ("Disappear", "Fade Out", "Fly Out", "to"),
        };
        // Two colors in stripes, half there.
        let stripes = (0..4).map(|i| ([0.36 + i as f32 * 0.07, 0.3, 0.035, 0.4], color));
        let mut add = |name: String, effect, picture: Vec<([f32; 4], u32)>| {
            let command = C::Animate { effect, exit };
            let mut t = Tile::new(name, move || boxes(&picture), command);
            t.enabled = can;
            t.help = "For the selected shapes in the slide show.";
            all.push(t);
        };
        add(appear.into(), E::Appear, vec![(middle, color)]);
        add(fade.into(), E::Fade, stripes.collect());
        for (side, name) in SIDES {
            // The usual one comes first and needs no direction in its name.
            let name = match side {
                Side::Bottom => fly.to_string(),
                _ => format!("{fly} {to} the {name}"),
            };
            add(name, E::Fly(side), flies(side, color));
        }
        let first = all.len() - 2 - SIDES.len();
        all[first].heading = Some(heading);
    }
    all
}

impl Shell {
    pub(super) fn slide_animation_groups(&self) -> Vec<Group> {
        let s = &self.slide_ribbon.state;
        let effects = gallery(
            Group::new("animation", "Animation", "sparkles"),
            "animation",
            effects,
            Button::new("animation-list", "sparkles", "All Animations")
                .letters("A")
                .help("How the selected shapes come and go in the slide show."),
        );
        let animated = s.animation.is_some();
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
        .enabled(animated)
        .drop(|shell, _| {
            let now = shell.slide_ribbon.state.animation.map(|a| a.1);
            Choices::new(TIMES.iter().map(|ms| {
                Entry::new(seconds(*ms))
                    .on(now == Some(*ms))
                    .does(C::AnimationTime(*ms))
            }))
        });
        let timing = Group::new("animation-timing", "Timing", "clock")
            .rows([vec![Small::from(start)], vec![Small::from(duration)]]);
        let order = Group::new("animation-order", "Effects of This Slide", "panel-right")
            .item(
                Button::new("animation-pane", "panel-right", "Animation Pane")
                    .big()
                    .letters("C")
                    .help("All effects of the slide in their order, beside it.")
                    .on(s.animation_pane)
                    .does(C::ToggleAnimationPane),
            )
            .item(
                Button::new("animation-remove", "trash-2", "Remove")
                    .letters("R")
                    .help("Take the effect off the selected shape.")
                    .enabled(animated)
                    .does(C::RemoveAnimation),
            );
        vec![effects, order, timing]
    }
}
