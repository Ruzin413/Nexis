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

impl Slide {
    /// The effects on shapes that are on the slide, in steps. The first
    /// step plays by itself when the slide comes up, and is empty when the
    /// first effect waits for a click; each further step takes a click.
    pub fn animation_steps(&self) -> Vec<Vec<Timed>> {
        let mut steps: Vec<Vec<Timed>> = vec![Vec::new()];
        // When the effect before starts, and when all before have ended.
        let (mut start, mut end) = (0u32, 0u32);
        for (index, a) in self.animations.iter().enumerate() {
            if self.find_shape(a.shape).is_none() {
                continue;
            }
            match a.start {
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

    /// Points the animations at the shapes' new ids, after a copy.
    pub(crate) fn renew_animations(&mut self, new: &HashMap<ShapeId, ShapeId>) {
        for a in &mut self.animations {
            if let Some(id) = new.get(&a.shape) {
                a.shape = *id;
            }
        }
    }
}
