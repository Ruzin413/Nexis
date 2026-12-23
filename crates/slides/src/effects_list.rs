//! The effects offered for shapes, with their options, and putting them on
//! the selected ones.

use std::sync::{Arc, LazyLock};

use ed_model::slides::{
    Animation, AnimationEffect, AnimationKind, AnimationStart, Edge, ShapeId, SlideError,
};
use ed_pptx::effect_names::name;
use ed_pptx::effects::{self, Preset};
use ed_text::Shaper;

use crate::editor::SlideEditor;

/// One effect of the gallery.
#[derive(Clone, Copy, Debug)]
pub struct OfferedEffect {
    pub name: &'static str,
    /// `Entrance`, `Emphasis`, `Exit` or `Motion Paths`.
    pub group: &'static str,
    class: &'static str,
    id: u32,
    options: Options,
}

type Options = &'static [(&'static str, u32)];

const ONE: Options = &[("", 0)];
const SIDES: Options = &[
    ("From Bottom", 4),
    ("From Left", 8),
    ("From Right", 2),
    ("From Top", 1),
];
const EIGHT: Options = &[
    ("From Bottom", 4),
    ("From Bottom-Left", 12),
    ("From Left", 8),
    ("From Top-Left", 9),
    ("From Top", 1),
    ("From Top-Right", 3),
    ("From Right", 2),
    ("From Bottom-Right", 6),
];
const TO_SIDES: Options = &[
    ("To Bottom", 4),
    ("To Left", 8),
    ("To Right", 2),
    ("To Top", 1),
];
const TO_EIGHT: Options = &[
    ("To Bottom", 4),
    ("To Bottom-Left", 12),
    ("To Left", 8),
    ("To Top-Left", 9),
    ("To Top", 1),
    ("To Top-Right", 3),
    ("To Right", 2),
    ("To Bottom-Right", 6),
];
const LINES: Options = &[("Horizontal", 10), ("Vertical", 5)];
const TILES: Options = &[("Across", 10), ("Down", 5)];
const HALVES: Options = &[
    ("Vertical In", 21),
    ("Vertical Out", 37),
    ("Horizontal In", 26),
    ("Horizontal Out", 42),
];
const IN_OUT: Options = &[("In", 16), ("Out", 32)];
const IN: Options = &[("", 16)];
const CORNERS: Options = &[
    ("Left Down", 12),
    ("Left Up", 9),
    ("Right Down", 6),
    ("Right Up", 3),
];
const SPOKES: Options = &[
    ("1 Spoke", 1),
    ("2 Spokes", 2),
    ("3 Spokes", 3),
    ("4 Spokes", 4),
    ("8 Spokes", 8),
];
const STRETCH: Options = &[
    ("Across", 10),
    ("From Bottom", 4),
    ("From Left", 8),
    ("From Right", 2),
    ("From Top", 1),
];
const ZOOM_IN: Options = &[
    ("In", 16),
    ("In from Slide Center", 528),
    ("In Slightly", 272),
    ("Out", 32),
    ("Out from Bottom", 36),
    ("Out Slightly", 288),
];
const ZOOM_OUT: Options = &[
    ("Out", 32),
    ("Out Slightly", 288),
    ("In", 16),
    ("In to Bottom", 20),
    ("In Slightly", 272),
];
const CENTER: Options = &[("Object Center", 16), ("Slide Center", 528)];
const CENTER_OUT: Options = &[("", 32)];

type Row = (&'static str, u32, Options);

/// The most used ones come first.
const IN_LIST: [Row; 47] = [
    ("Appear", 1, ONE),
    ("Fade", 10, ONE),
    ("Fly In", 2, EIGHT),
    ("Float In", 42, ONE),
    ("Float Down", 47, ONE),
    ("Split", 16, HALVES),
    ("Wipe", 22, SIDES),
    ("Wheel", 21, SPOKES),
    ("Random Bars", 14, LINES),
    ("Grow & Turn", 31, ONE),
    ("Zoom", 53, CENTER),
    ("Swivel", 45, ONE),
    ("Bounce", 26, ONE),
    ("Circle", 6, IN_OUT),
    ("Box", 4, IN_OUT),
    ("Diamond", 8, IN_OUT),
    ("Plus", 13, IN_OUT),
    ("Blinds", 3, LINES),
    ("Checkerboard", 5, TILES),
    ("Dissolve In", 9, ONE),
    ("Peek In", 12, SIDES),
    ("Strips", 18, CORNERS),
    ("Wedge", 20, ONE),
    ("Expand", 55, ONE),
    ("Basic Zoom", 23, ZOOM_IN),
    ("Stretch", 17, STRETCH),
    ("Crawl In", 7, SIDES),
    ("Ease In", 29, ONE),
    ("Rise Up", 37, ONE),
    ("Spinner", 49, ONE),
    ("Center Revolve", 43, ONE),
    ("Basic Swivel", 19, LINES),
    ("Boomerang", 25, ONE),
    ("Credits", 28, ONE),
    ("Curve Up", 52, ONE),
    ("Drop", 38, ONE),
    ("Flip", 56, ONE),
    ("Float", 30, ONE),
    ("Fold", 58, ONE),
    ("Glide", 54, ONE),
    ("Pinwheel", 35, ONE),
    ("Spiral In", 15, ONE),
    ("Light Speed", 34, ONE),
    ("Thread", 39, ONE),
    ("Unfold", 40, ONE),
    ("Whip", 41, ONE),
    ("Compress", 50, ONE),
];

const OUT_LIST: [Row; 30] = [
    ("Disappear", 1, ONE),
    ("Fade Out", 10, ONE),
    ("Fly Out", 2, TO_EIGHT),
    ("Float Out", 42, ONE),
    ("Split Out", 16, HALVES),
    ("Wipe Out", 22, SIDES),
    ("Wheel Out", 21, SPOKES),
    ("Random Bars Out", 14, LINES),
    ("Shrink & Turn", 31, ONE),
    ("Zoom Out", 53, CENTER_OUT),
    ("Swivel Out", 45, ONE),
    ("Bounce Out", 26, ONE),
    ("Circle Out", 6, IN),
    ("Box Out", 4, IN),
    ("Diamond Out", 8, IN),
    ("Plus Out", 13, IN),
    ("Blinds Out", 3, LINES),
    ("Checkerboard Out", 5, TILES),
    ("Dissolve Out", 9, ONE),
    ("Peek Out", 12, TO_SIDES),
    ("Strips Out", 18, CORNERS),
    ("Wedge Out", 20, ONE),
    ("Contract", 55, ONE),
    ("Basic Zoom Out", 23, ZOOM_OUT),
    ("Collapse", 17, STRETCH),
    ("Sink Down", 37, ONE),
    ("Spinner Out", 49, ONE),
    ("Pinwheel Out", 35, ONE),
    ("Spiral Out", 15, ONE),
    ("Whip Out", 41, ONE),
];

const STAY_LIST: [Row; 16] = [
    ("Pulse", 26, ONE),
    ("Color Pulse", 27, ONE),
    ("Teeter", 32, ONE),
    ("Spin", 8, ONE),
    ("Grow", 6, ONE),
    ("Desaturate", 25, ONE),
    ("Darken", 24, ONE),
    ("Lighten", 30, ONE),
    ("Transparency", 9, ONE),
    ("Object Color", 19, ONE),
    ("Opposite Color", 21, ONE),
    ("Line Color", 7, &[("", 2)]),
    ("Fill Color", 1, &[("", 2)]),
    ("Font Color", 3, &[("", 2)]),
    ("Wave", 34, ONE),
    ("Blink", 35, ONE),
];

const PATH_LIST: [Row; 27] = [
    ("Line Right", 63, ONE),
    ("Line Left", 35, ONE),
    ("Line Down", 42, ONE),
    ("Line Up", 64, ONE),
    ("Diagonal Down", 49, ONE),
    ("Diagonal Up", 56, ONE),
    ("Circle Path", 1, ONE),
    ("Square Path", 7, ONE),
    ("Diamond Path", 3, ONE),
    ("Triangle Path", 13, ONE),
    ("Right Triangle", 2, ONE),
    ("Parallelogram", 14, ONE),
    ("Trapezoid", 8, ONE),
    ("Pentagon", 15, ONE),
    ("Hexagon", 4, ONE),
    ("Octagon", 10, ONE),
    ("4-Point Star", 16, ONE),
    ("5-Point Star", 5, ONE),
    ("6-Point Star", 11, ONE),
    ("8-Point Star", 17, ONE),
    ("Heart", 9, ONE),
    ("Teardrop", 18, ONE),
    ("Crescent", 6, ONE),
    ("Oval", 12, ONE),
    ("Figure Eight", 26, ONE),
    ("Upright Eight", 22, ONE),
    ("Loops", 24, ONE),
];

impl OfferedEffect {
    /// The names of its options and what they are in the file.
    pub fn options(&self) -> impl Iterator<Item = (&'static str, Preset)> + '_ {
        let of = |(name, option): &(&'static str, u32)| (*name, (self.class, self.id, *option));
        self.options.iter().map(of)
    }

    pub fn preset(&self, option: usize) -> Option<Preset> {
        let (_, option) = self.options.get(option)?;
        Some((self.class, self.id, *option))
    }
}

/// Every effect offered, in groups.
pub fn offered() -> &'static [OfferedEffect] {
    static ALL: LazyLock<Vec<OfferedEffect>> = LazyLock::new(|| {
        let groups: [(&str, &str, &[Row]); 4] = [
            ("Entrance", "entr", &IN_LIST),
            ("Emphasis", "emph", &STAY_LIST),
            ("Exit", "exit", &OUT_LIST),
            ("Motion Paths", "path", &PATH_LIST),
        ];
        let one = |(group, class, rows): (&'static str, &'static str, &'static [Row])| {
            rows.iter().map(move |&(name, id, options)| OfferedEffect {
                name,
                group,
                class,
                id,
                options,
            })
        };
        groups.into_iter().flat_map(one).collect()
    });
    &ALL
}

const EDGES: [(Edge, u32); 4] = [
    (Edge::Top, 1),
    (Edge::Right, 2),
    (Edge::Bottom, 4),
    (Edge::Left, 8),
];

fn preset_of(a: &Animation) -> Option<Preset> {
    let class = match a.kind {
        AnimationKind::Exit => "exit",
        _ => "entr",
    };
    Some(match &a.effect {
        AnimationEffect::Appear => (class, 1, 0),
        AnimationEffect::Fade => (class, 10, 0),
        AnimationEffect::Fly(edge) => {
            let option = EDGES.iter().find(|e| e.0 == *edge)?.1;
            (class, 2, option)
        }
        AnimationEffect::Other { raw, .. } => effects::preset(raw)?,
    })
}

/// Where an effect is in [`offered`], and which of its options it has.
pub fn place_of(a: &Animation) -> Option<(usize, usize)> {
    let preset = preset_of(a)?;
    offered().iter().enumerate().find_map(|(i, o)| {
        let option = o.options().position(|x| x.1 == preset)?;
        Some((i, option))
    })
}

/// The effect a preset is, on a shape, with the time it takes by itself.
pub fn animation(shape: ShapeId, preset: Preset) -> Option<Animation> {
    let kind = effects::kind(preset);
    let raw = effects::markup(preset)?;
    let edge = EDGES.iter().find(|e| e.1 == preset.2).map(|e| e.0);
    let effect = match (preset.1, edge) {
        _ if !matches!(preset.0, "entr" | "exit") => None,
        (1, _) => Some(AnimationEffect::Appear),
        (10, _) => Some(AnimationEffect::Fade),
        (2, Some(edge)) => Some(AnimationEffect::Fly(edge)),
        _ => None,
    };
    let effect = effect.unwrap_or_else(|| AnimationEffect::Other {
        name: name(preset.0, preset.1).to_string(),
        raw: Arc::from(raw),
    });
    let mut a = Animation::new(shape, effect, kind);
    if a.duration > 0 {
        a.duration = effects::effect(raw)?.long;
    }
    Some(a)
}

impl<S: Shaper> SlideEditor<S> {
    /// Gives each selected shape this effect instead of those it has, all on
    /// one click. The time and start of the one it had stay when it is only
    /// another option. An effect chosen in the list is the only one to go.
    pub fn choose_effect(&mut self, preset: Preset) -> Result<(), SlideError> {
        let ids = self.to_animate();
        if let &[at] = self.chosen_animations().as_slice() {
            return self.change_animations("Animation", |all| {
                let old = &mut all[at];
                if let Some(new) = animation(old.shape, preset) {
                    let (start, delay, trigger) = (old.start, old.delay, old.trigger);
                    *old = Animation {
                        start,
                        delay,
                        trigger,
                        ..new
                    };
                }
            });
        }
        self.change_animations("Animation", |all| {
            let mut first = true;
            for id in ids {
                let Some(mut new) = animation(id, preset) else {
                    continue;
                };
                let at = all.iter().position(|a| a.shape == id);
                if let Some(old) = at.map(|i| &all[i]) {
                    new.start = old.start;
                    new.delay = old.delay;
                    new.trigger = old.trigger;
                } else if !first {
                    new.start = AnimationStart::WithPrevious;
                }
                first = false;
                all.retain(|a| a.shape != id);
                let at = at.unwrap_or(all.len()).min(all.len());
                all.insert(at, new);
            }
        })
    }

    /// Adds this effect to those the selected shapes have.
    pub fn add_effect(&mut self, preset: Preset) -> Result<(), SlideError> {
        let ids = self.to_animate();
        self.change_animations("Add Animation", |all| {
            let new = ids.iter().filter_map(|id| animation(*id, preset));
            for (i, mut a) in new.enumerate() {
                if i > 0 {
                    a.start = AnimationStart::WithPrevious;
                }
                all.push(a);
            }
        })?;
        // The new ones are what the timing is of now.
        self.effect_chosen = None;
        if let [id] = ids[..]
            && let Some(last) = self
                .animations()
                .iter()
                .rposition(|a| a.shape == id && a.trigger.is_none())
        {
            self.choose_animation(last);
        }
        Ok(())
    }

    /// Another option for the effect at `index`; all else stays.
    pub fn set_effect_option(&mut self, index: usize, preset: Preset) -> Result<(), SlideError> {
        self.change_animations("Effect Options", |all| {
            if let Some(a) = all.get_mut(index)
                && let Some(new) = animation(a.shape, preset)
            {
                (a.effect, a.kind) = (new.effect, new.kind);
            }
        })
    }

    /// Changes when and how often the effect at `index` plays.
    pub fn time_effect(
        &mut self,
        index: usize,
        label: &str,
        change: impl FnOnce(&mut Animation),
    ) -> Result<(), SlideError> {
        self.change_animations(label, |all| {
            if let Some(a) = all.get_mut(index) {
                change(a);
            }
        })
    }

    /// Moves the current effect one place on or back among those listed.
    pub fn nudge_animation(&mut self, on: bool) -> Result<(), SlideError> {
        let listed = self.listed_animations();
        let Some(now) = self.current_animation() else {
            return Ok(());
        };
        let Some(row) = listed.iter().position(|i| *i == now) else {
            return Ok(());
        };
        // Among those that wait for the same click.
        let trigger = self.animations()[now].trigger;
        let with = |i: &usize| self.animations()[*i].trigger == trigger;
        let gap = if on {
            listed.get(row + 1).copied().filter(with).map(|i| i + 1)
        } else {
            row.checked_sub(1).map(|r| listed[r]).filter(with)
        };
        match gap {
            Some(gap) => self.move_animation(now, gap),
            None => Ok(()),
        }
    }

    /// The effects of the first selected shape, for others.
    pub fn copy_animations(&self) -> Vec<Animation> {
        let ids = self.to_animate();
        let first = ids.first();
        let all = self.animations().iter();
        all.filter(|a| Some(&a.shape) == first).cloned().collect()
    }

    /// Gives the selected shapes these effects instead of theirs.
    pub fn paste_animations(&mut self, new: &[Animation]) -> Result<(), SlideError> {
        let ids = self.to_animate();
        self.change_animations("Animation Painter", |all| {
            all.retain(|a| !ids.contains(&a.shape));
            for shape in ids {
                all.extend(new.iter().map(|a| Animation { shape, ..a.clone() }));
            }
        })
    }
}

#[cfg(test)]
#[path = "effects_list_tests.rs"]
mod tests;
