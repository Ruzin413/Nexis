//! Animations: how shapes come and go in the slide show, step by step.

use std::collections::HashMap;
use std::sync::Arc;

use super::*;

/// The most effects one slide may have.
pub const MAX_ANIMATIONS: usize = 2_000;

/// A side of the slide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AnimationEffect {
    /// There or gone at once.
    Appear,
    Fade,
    /// In from an edge of the slide, or out to it.
    Fly(Edge),
    /// Another effect, or one on a part of the text, by a name to show and
    /// its whole markup. The slide show plays it as [`Appear`] when it
    /// brings the shape in or takes it away.
    ///
    /// [`Appear`]: AnimationEffect::Appear
    Other {
        name: String,
        raw: Arc<str>,
    },
}

/// What an effect does to its shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AnimationKind {
    Entrance,
    Exit,
    /// It is there before and after.
    Emphasis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AnimationStart {
    OnClick,
    /// Together with the effect before it.
    WithPrevious,
    /// When the effects before it are done.
    AfterPrevious,
}

/// One effect on one shape. Effects on shapes no longer on the slide are
/// skipped, so that undo brings both back.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Animation {
    pub shape: ShapeId,
    pub effect: AnimationEffect,
    pub kind: AnimationKind,
    pub start: AnimationStart,
    /// Milliseconds.
    pub duration: u32,
    /// Milliseconds to wait before it starts.
    pub delay: u32,
    /// How often it plays, in thousandths; [`FOREVER`] until the slide
    /// goes on.
    pub repeat: u32,
    /// Every time it goes back again.
    pub back: bool,
    /// It waits for a click on this shape, apart from the slide's other
    /// effects. See [`Slide::trigger`].
    pub trigger: Option<ShapeId>,
}

/// An [`Animation::repeat`] without an end.
pub const FOREVER: u32 = u32::MAX;

impl Animation {
    pub fn new(shape: ShapeId, effect: AnimationEffect, kind: AnimationKind) -> Self {
        let duration = if effect == AnimationEffect::Appear {
            0
        } else {
            500
        };
        Animation {
            shape,
            effect,
            kind,
            start: AnimationStart::OnClick,
            duration,
            delay: 0,
            repeat: 1000,
            back: false,
            trigger: None,
        }
    }

    /// Milliseconds it takes with all its repeats. One without an end lets
    /// the next begin after its first time.
    pub fn length(&self) -> u32 {
        let run = u64::from(self.duration) * if self.back { 2 } else { 1 };
        let times = match self.repeat {
            FOREVER => 1000,
            n => u64::from(n),
        };
        (run * times / 1000).min(86_400_000) as u32
    }

    pub(crate) fn check(&self) -> Result<(), SlideError> {
        // An hour.
        let endless = self.repeat != FOREVER && self.repeat > 100_000_000;
        if self.duration > 3_600_000 || self.delay > 3_600_000 || endless {
            return Err(SlideError::BadIndex(self.duration as usize));
        }
        Ok(())
    }
}

/// One effect placed in its step: when it starts and ends, in milliseconds
/// from the start of the step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timed {
    /// Position in [`Slide::animations`].
    pub index: usize,
    pub from: u32,
    pub to: u32,
}

/// Effects in steps. Without `own_start` the first one makes a step of its
/// own, however it starts.
fn steps<'a>(
    effects: impl Iterator<Item = (usize, &'a Animation)>,
    own_start: bool,
) -> Vec<Vec<Timed>> {
    let mut steps: Vec<Vec<Timed>> = Vec::new();
    if own_start {
        steps.push(Vec::new());
    }
    // When the effect before starts, and when all before have ended.
    let (mut start, mut end) = (0u32, 0u32);
    for (index, a) in effects {
        match a.start {
            _ if steps.is_empty() => steps.push(Vec::new()),
            AnimationStart::OnClick => {
                steps.push(Vec::new());
                (start, end) = (0, 0);
            }
            AnimationStart::WithPrevious => {}
            AnimationStart::AfterPrevious => start = end,
        }
        let from = start.saturating_add(a.delay);
        let to = from.saturating_add(a.length());
        end = end.max(to);
        if let Some(step) = steps.last_mut() {
            step.push(Timed { index, from, to });
        }
    }
    steps
}

impl Slide {
    /// The shape an effect waits for a click on. Once that is gone, the
    /// effect is one of the slide's own again.
    pub fn trigger(&self, a: &Animation) -> Option<ShapeId> {
        a.trigger.filter(|id| self.find_shape(*id).is_some())
    }

    /// The effects on shapes that are on the slide, in steps. The first
    /// step plays by itself when the slide comes up, and is empty when the
    /// first effect waits for a click; each further step takes a click.
    pub fn animation_steps(&self) -> Vec<Vec<Timed>> {
        let all = self.animations.iter().enumerate();
        let main =
            all.filter(|(_, a)| self.find_shape(a.shape).is_some() && self.trigger(a).is_none());
        steps(main, true)
    }

    /// The shapes that play effects when clicked, each with its steps: one
    /// for every click on it.
    pub fn triggered_steps(&self) -> Vec<(ShapeId, Vec<Vec<Timed>>)> {
        let mut groups: Vec<(ShapeId, Vec<(usize, &Animation)>)> = Vec::new();
        let mut places: HashMap<ShapeId, usize> = HashMap::new();
        for (i, a) in self.animations.iter().enumerate() {
            let Some(trigger) = self.trigger(a) else {
                continue;
            };
            if self.find_shape(a.shape).is_none() {
                continue;
            }
            let at = *places.entry(trigger).or_insert_with(|| {
                groups.push((trigger, Vec::new()));
                groups.len() - 1
            });
            groups[at].1.push((i, a));
        }
        groups
            .into_iter()
            .map(|(id, effects)| (id, steps(effects.into_iter(), false)))
            .collect()
    }

    /// Points the animations at the shapes' new ids, after a copy.
    pub(crate) fn renew_animations(&mut self, new: &HashMap<ShapeId, ShapeId>) {
        for a in &mut self.animations {
            if let Some(id) = new.get(&a.shape) {
                a.shape = *id;
            }
            if let Some(id) = a.trigger.as_mut()
                && let Some(new) = new.get(id)
            {
                *id = *new;
            }
        }
    }
}

/// Puts the slide's own effects first, then those of each trigger together.
pub fn sort_by_trigger(list: &mut [Animation]) {
    let mut order: HashMap<Option<ShapeId>, usize> = HashMap::from([(None, 0)]);
    for a in list.iter() {
        let next = order.len();
        order.entry(a.trigger).or_insert(next);
    }
    list.sort_by_key(|a| order[&a.trigger]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_with_a_trigger_have_steps_of_their_own() {
        let (mut slide, ids) = {
            let mut slide = Slide::new(LayoutId(1));
            let ids: Vec<ShapeId> = (1..=3).map(ShapeId).collect();
            for id in &ids {
                let t = Transform::new(0, 0, 10, 10);
                slide.shapes.push(Shape::geometry(*id, t, Geometry::Rect));
            }
            (slide, ids)
        };
        let effect = |shape: usize, start, trigger: Option<ShapeId>| Animation {
            start,
            trigger,
            ..Animation::new(ids[shape], AnimationEffect::Fade, AnimationKind::Entrance)
        };
        use AnimationStart::{AfterPrevious, OnClick, WithPrevious};
        let button = Some(ids[2]);
        slide.animations = vec![
            effect(1, WithPrevious, button),
            effect(0, OnClick, None),
            effect(0, AfterPrevious, button),
            effect(1, OnClick, button),
        ];
        let places = |steps: &[Vec<Timed>]| -> Vec<Vec<(usize, u32)>> {
            let step = |s: &Vec<Timed>| s.iter().map(|t| (t.index, t.from)).collect();
            steps.iter().map(step).collect()
        };
        assert_eq!(places(&slide.animation_steps()), [vec![], vec![(1, 0)]]);
        let own = slide.triggered_steps();
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].0, ids[2]);
        assert_eq!(places(&own[0].1), [vec![(0, 0), (2, 500)], vec![(3, 0)]]);
        // Without the button they are the slide's own.
        slide.shapes.pop();
        assert!(slide.triggered_steps().is_empty());
        assert_eq!(
            places(&slide.animation_steps()),
            [vec![(0, 0)], vec![(1, 0), (2, 500)], vec![(3, 0)]]
        );
        let mut list = slide.animations.clone();
        sort_by_trigger(&mut list);
        assert_eq!(list[0].trigger, None);
        assert_eq!(
            list[1..],
            [&slide.animations[..1], &slide.animations[2..]].concat()
        );
    }
}
