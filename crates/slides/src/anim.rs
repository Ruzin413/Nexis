//! Animations: adding, timing and ordering effects, and what a moment of
//! the slide show looks like.

use std::collections::HashMap;
use std::ops::Range;

use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Animation, AnimationEffect, AnimationKind, AnimationStart, Edge, ShapeId, Slide, SlideError,
    Timed,
};
use ed_render::Rect;
use ed_text::Shaper;

use crate::editor::SlideEditor;
use crate::scene::SlideScene;

impl<S: Shaper> SlideEditor<S> {
    /// The current slide's effects, in the order they play. Those on shapes
    /// that were deleted are not shown and play no part.
    pub fn animations(&self) -> &[Animation] {
        self.slide().map_or(&[], |s| &s.animations)
    }

    fn slide(&self) -> Option<&Slide> {
        self.deck.pres.slide(self.deck.view.slide?)
    }

    /// Positions of the effects to show in the list.
    pub fn listed_animations(&self) -> Vec<usize> {
        let Some(slide) = self.slide() else {
            return Vec::new();
        };
        let there = |i: &usize| slide.find_shape(slide.animations[*i].shape).is_some();
        (0..slide.animations.len()).filter(there).collect()
    }

    /// The shapes an effect goes on: those selected, a group whole.
    fn to_animate(&self) -> Vec<ShapeId> {
        let Some(slide) = self.slide() else {
            return Vec::new();
        };
        let mut ids: Vec<ShapeId> = Vec::new();
        for id in &self.deck.view.shapes {
            if let Some(top) = slide.outermost(*id)
                && !ids.contains(&top.id)
            {
                ids.push(top.id);
            }
        }
        ids
    }

    /// The last effect on what is selected: the one its timing is of.
    pub fn current_animation(&self) -> Option<usize> {
        let ids = self.to_animate();
        let all = self.animations();
        all.iter().rposition(|a| ids.contains(&a.shape))
    }

    fn change_animations(
        &mut self,
        label: &str,
        change: impl FnOnce(&mut Vec<Animation>),
    ) -> Result<(), SlideError> {
        let Some(slide) = self.deck.view.slide else {
            return Ok(());
        };
        let mut animations = self.animations().to_vec();
        change(&mut animations);
        if animations == self.animations() {
            return Ok(());
        }
        let op = SlideOp::SetAnimations { slide, animations };
        self.history.end_merge();
        let r = self.edit(label, None, vec![op], |_, v| v.clone());
        self.history.end_merge();
        r
    }

    /// Adds an effect to each selected shape, together on one click.
    pub fn animate(
        &mut self,
        effect: AnimationEffect,
        kind: AnimationKind,
    ) -> Result<(), SlideError> {
        let ids = self.to_animate();
        self.change_animations("Add animation", |all| {
            for (i, id) in ids.into_iter().enumerate() {
                let mut a = Animation::new(id, effect.clone(), kind);
                if i > 0 {
                    a.start = AnimationStart::WithPrevious;
                }
                all.push(a);
            }
        })
    }

    /// When the effect at `index` starts.
    pub fn set_animation_start(
        &mut self,
        index: usize,
        start: AnimationStart,
    ) -> Result<(), SlideError> {
        self.change_animations("Animation start", |all| {
            if let Some(a) = all.get_mut(index) {
                a.start = start;
            }
        })
    }

    /// Milliseconds. An effect without movement has none, and one that is
    /// not known keeps its own.
    pub fn set_animation_time(&mut self, index: usize, ms: u32) -> Result<(), SlideError> {
        self.change_animations("Animation duration", |all| {
            if let Some(a) = all.get_mut(index)
                && matches!(a.effect, AnimationEffect::Fade | AnimationEffect::Fly(_))
            {
                a.duration = ms;
            }
        })
    }

    pub fn remove_animation(&mut self, index: usize) -> Result<(), SlideError> {
        self.change_animations("Remove animation", |all| {
            if index < all.len() {
                all.remove(index);
            }
        })
    }

    /// Every effect of the selected shapes.
    pub fn remove_animations(&mut self) -> Result<(), SlideError> {
        let ids = self.to_animate();
        self.change_animations("Remove animation", |all| {
            all.retain(|a| !ids.contains(&a.shape));
        })
    }

    /// Moves the effect at `from` to the gap before `gap`.
    pub fn move_animation(&mut self, from: usize, gap: usize) -> Result<(), SlideError> {
        self.change_animations("Reorder animation", |all| {
            if from < all.len() {
                let a = all.remove(from);
                let to = if gap > from { gap - 1 } else { gap };
                all.insert(to.min(all.len()), a);
            }
        })
    }
}

/// How a shape shows at a moment of the slide show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    /// 0 to 1.
    pub alpha: f32,
    /// How far from its place, slide pixels.
    pub dx: f32,
    pub dy: f32,
}

/// The effects of one slide, ready to play.
#[derive(Clone, Debug, Default)]
pub struct Playback {
    animations: Vec<Animation>,
    steps: Vec<Vec<Timed>>,
    /// Where the animated shapes are.
    frames: HashMap<ShapeId, Rect>,
    size: (f32, f32),
}

impl Playback {
    pub fn new(slide: &Slide, scene: &SlideScene) -> Playback {
        let steps = slide.animation_steps();
        if steps.iter().all(Vec::is_empty) {
            return Playback {
                steps,
                ..Playback::default()
            };
        }
        let mut frames = HashMap::new();
        let mut animations = slide.animations.clone();
        for a in &mut animations {
            // An effect inside a group is played on the whole of it.
            if let Some(top) = slide.outermost(a.shape) {
                a.shape = top.id;
            }
            if let Some(b) = scene.shape(a.shape) {
                frames.insert(a.shape, b.bounds());
            }
        }
        Playback {
            animations,
            steps,
            frames,
            size: (scene.width, scene.height),
        }
    }

    /// Clicks the slide takes before the show moves on.
    pub fn clicks(&self) -> usize {
        self.steps.len().saturating_sub(1)
    }

    /// Milliseconds a step takes; step 0 plays by itself.
    pub fn length(&self, step: usize) -> u32 {
        let step = self.steps.get(step).into_iter().flatten();
        step.map(|t| t.to).max().unwrap_or(0)
    }

    /// How each animated shape shows `ms` into step `step`: `None` when it
    /// is not there. Shapes that are not in the result show as they are.
    pub fn at(&self, step: usize, ms: u32) -> HashMap<ShapeId, Option<Shown>> {
        let still = Shown {
            alpha: 1.0,
            dx: 0.0,
            dy: 0.0,
        };
        let mut out: HashMap<ShapeId, Option<Shown>> = HashMap::new();
        for (n, steps) in self.steps.iter().enumerate() {
            for t in steps {
                let a = &self.animations[t.index];
                // Before its first effect: hidden if that brings it in.
                let first = (a.kind != AnimationKind::Entrance).then_some(still);
                let now = out.entry(a.shape).or_insert(first);
                if n > step || (n == step && ms < t.from) {
                    continue;
                }
                let done = if n < step || ms >= t.to {
                    1.0
                } else {
                    (ms - t.from) as f32 / (t.to - t.from).max(1) as f32
                };
                // How much of the shape's arrival there is.
                let here = match a.kind {
                    AnimationKind::Entrance => done,
                    AnimationKind::Exit => 1.0 - done,
                    AnimationKind::Emphasis => continue,
                };
                *now = if here <= 0.0 && a.kind == AnimationKind::Exit {
                    None
                } else {
                    Some(self.partly(a, here))
                };
            }
        }
        out
    }

    /// The slide's items at that moment, back to front: ranges of
    /// [`SlideScene::items`] that show the same way.
    pub fn parts(&self, scene: &SlideScene, step: usize, ms: u32) -> Vec<(Range<usize>, Shown)> {
        let still = Shown {
            alpha: 1.0,
            dx: 0.0,
            dy: 0.0,
        };
        let now = self.at(step, ms);
        let mut out: Vec<(Range<usize>, Shown)> = Vec::new();
        let mut add = |range: Range<usize>, shown: Shown| match out.last_mut() {
            _ if range.is_empty() => {}
            Some((last, s)) if *s == shown && last.end == range.start => last.end = range.end,
            _ => out.push((range, shown)),
        };
        let first = scene.parts.first().map_or(scene.items.len(), |p| p.1.start);
        add(0..first, still);
        for (id, range) in &scene.parts {
            if let Some(shown) = now.get(id).copied().unwrap_or(Some(still)) {
                add(range.clone(), shown);
            }
        }
        out
    }

    fn partly(&self, a: &Animation, here: f32) -> Shown {
        let mut s = Shown {
            alpha: 1.0,
            dx: 0.0,
            dy: 0.0,
        };
        match &a.effect {
            AnimationEffect::Fade => s.alpha = here,
            AnimationEffect::Fly(edge) => {
                let f = self.frames.get(&a.shape).copied().unwrap_or_default();
                let away = 1.0 - here;
                match edge {
                    Edge::Left => s.dx = -(f.x + f.w) * away,
                    Edge::Right => s.dx = (self.size.0 - f.x) * away,
                    Edge::Top => s.dy = -(f.y + f.h) * away,
                    Edge::Bottom => s.dy = (self.size.1 - f.y) * away,
                }
            }
            _ => {}
        }
        s
    }
}
