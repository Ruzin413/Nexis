//! Animations: adding, timing and ordering effects, and what a moment of
//! the slide show looks like.

use std::collections::HashMap;
use std::ops::Range;

use ed_model::doc::{Color, Theme};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Animation, AnimationEffect, AnimationKind, AnimationStart, ColorMap, Edge, FOREVER,
    Presentation, ShapeId, Slide, SlideError, SlideId, Timed, resolve_rgb,
};
use ed_pptx::effects::{self, Act, Effect, ToColor};
use ed_render::Rect;
use ed_text::Shaper;

use crate::editor::SlideEditor;
use crate::moves::{self, Shown};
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
    pub(crate) fn to_animate(&self) -> Vec<ShapeId> {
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

    /// The effect chosen in the list, or else the last one on what is
    /// selected: the one the timing is of.
    pub fn current_animation(&self) -> Option<usize> {
        self.chosen_animations().last().copied()
    }

    /// The effect chosen in the list, or else all on what is selected.
    pub fn chosen_animations(&self) -> Vec<usize> {
        if let Some(i) = self.one_chosen() {
            return vec![i];
        }
        let ids = self.to_animate();
        let all = self.animations().iter().enumerate();
        let on = all.filter(|(_, a)| ids.contains(&a.shape));
        on.map(|(i, _)| i).collect()
    }

    fn one_chosen(&self) -> Option<usize> {
        let (slide, shape, which) = self.effect_chosen?;
        if self.deck.view.slide != Some(slide) || self.to_animate() != [shape] {
            return None;
        }
        let all = self.animations().iter().enumerate();
        let mut own = all.filter(|(_, a)| a.shape == shape);
        own.nth(which).map(|(i, _)| i)
    }

    /// Chooses one effect in the list, and its shape with it.
    pub fn choose_animation(&mut self, index: usize) {
        let all = self.animations();
        let Some(shape) = all.get(index).map(|a| a.shape) else {
            return;
        };
        let which = all[..index].iter().filter(|a| a.shape == shape).count();
        if self.to_animate() != [shape] {
            self.select_shapes(vec![shape]);
        }
        self.effect_chosen = self.deck.view.slide.map(|s| (s, shape, which));
    }

    pub(crate) fn change_animations(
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

    /// Milliseconds. An effect without movement has none.
    pub fn set_animation_time(&mut self, index: usize, ms: u32) -> Result<(), SlideError> {
        self.change_animations("Animation duration", |all| {
            if let Some(a) = all.get_mut(index)
                && a.duration > 0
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

    /// The effect chosen in the list, or else every one of the selected
    /// shapes.
    pub fn remove_animations(&mut self) -> Result<(), SlideError> {
        let gone = self.chosen_animations();
        self.effect_chosen = None;
        self.change_animations("Remove animation", |all| {
            let mut at = 0..;
            all.retain(|_| !at.next().is_some_and(|i| gone.contains(&i)));
        })
    }

    /// Moves the effect at `from` to the gap before `gap`.
    pub fn move_animation(&mut self, from: usize, gap: usize) -> Result<(), SlideError> {
        let count = self.animations().len();
        if from >= count {
            return Ok(());
        }
        let to = if gap > from { gap - 1 } else { gap };
        let to = to.min(count - 1);
        self.change_animations("Reorder animation", |all| {
            let a = all.remove(from);
            all.insert(to, a);
        })?;
        self.choose_animation(to);
        Ok(())
    }
}

/// The effects of one slide, ready to play.
#[derive(Clone, Debug, Default)]
pub struct Playback {
    animations: Vec<Animation>,
    /// What each does, one run of it.
    effects: Vec<Option<Effect>>,
    steps: Vec<Vec<Timed>>,
    /// Where the animated shapes are.
    frames: HashMap<ShapeId, Rect>,
    size: (f32, f32),
}

/// What an effect does, by its markup or that of its preset.
fn effect_of(a: &Animation) -> Option<Effect> {
    let out = a.kind == AnimationKind::Exit;
    let preset = |id, option| {
        let class = if out { "exit" } else { "entr" };
        effects::effect(effects::markup((class, id, option))?)
    };
    match &a.effect {
        AnimationEffect::Appear => preset(1, 0),
        AnimationEffect::Fade => preset(10, 0),
        AnimationEffect::Fly(edge) => {
            let option = match edge {
                Edge::Top => 1,
                Edge::Right => 2,
                Edge::Bottom => 4,
                Edge::Left => 8,
            };
            preset(2, option)
        }
        AnimationEffect::Other { raw, .. } => effects::effect(raw),
    }
}

impl Playback {
    /// The effects of a slide of `pres` whose drawing is `scene`.
    pub fn of(pres: &Presentation, slide: SlideId, scene: &SlideScene) -> Playback {
        let Some(s) = pres.slide(slide) else {
            return Playback::default();
        };
        let mut play = Playback::new(s, scene);
        let tracks = play.effects.iter_mut().flatten();
        for t in tracks.flat_map(|e| &mut e.tracks) {
            if let Act::Color(_, ToColor::To(c)) = &mut t.act {
                *c = Color::Rgb(pres.rgb(slide, c));
            }
        }
        play
    }

    /// The same with only the effects at these places in the slide's list.
    pub fn only(
        pres: &Presentation,
        slide: SlideId,
        scene: &SlideScene,
        effects: &[usize],
    ) -> Playback {
        let mut play = Playback::of(pres, slide, scene);
        for step in &mut play.steps {
            step.retain(|t| effects.contains(&t.index));
            // They begin at once.
            let first = step.iter().map(|t| t.from).min().unwrap_or(0);
            for t in step {
                (t.from, t.to) = (t.from - first, t.to - first);
            }
        }
        play.steps.retain(|s| !s.is_empty());
        // Nothing plays by itself.
        play.steps.insert(0, Vec::new());
        play
    }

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
        let effects = animations.iter().map(|a| {
            let mut e = effect_of(a)?;
            e.times = match a.repeat {
                FOREVER => f32::INFINITY,
                n => n as f32 / 1000.0,
            };
            e.back = a.back;
            Some(e)
        });
        Playback {
            effects: effects.collect(),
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

    /// Whether something in a step moves until the next one.
    pub fn is_endless(&self, step: usize) -> bool {
        let mut step = self.steps.get(step).into_iter().flatten();
        step.any(|t| self.animations[t.index].repeat == FOREVER)
    }

    /// How each animated shape shows `ms` into step `step`: `None` when it
    /// is not there. Shapes that are not in the result show as they are.
    pub fn at(&self, step: usize, ms: u32) -> HashMap<ShapeId, Option<Shown>> {
        // Shapes with whether they are there.
        let mut all: HashMap<ShapeId, (Shown, bool)> = HashMap::new();
        for (n, steps) in self.steps.iter().enumerate() {
            for t in steps {
                let a = &self.animations[t.index];
                // Before its first effect: hidden if that brings it in.
                let first = (Shown::default(), a.kind != AnimationKind::Entrance);
                let (shown, seen) = all.entry(a.shape).or_insert(first);
                if n > step || (n == step && ms < t.from) {
                    continue;
                }
                let since = if n < step { u32::MAX } else { ms - t.from };
                let frame = self.frames.get(&a.shape).copied().unwrap_or_default();
                match &self.effects[t.index] {
                    Some(e) => {
                        let time = (since, a.duration);
                        moves::play(e, time, frame, self.size, &plain, shown, seen);
                    }
                    None => *seen = true,
                }
                // Whatever the markup says of it.
                if since >= t.to - t.from && a.repeat != FOREVER {
                    match a.kind {
                        AnimationKind::Entrance => *seen = true,
                        AnimationKind::Exit => *seen = false,
                        AnimationKind::Emphasis => {}
                    }
                }
            }
        }
        let shown = all.into_iter();
        shown
            .map(|(id, (s, seen))| (id, seen.then(|| s.settled())))
            .collect()
    }

    /// The slide's items at that moment, back to front: ranges of
    /// [`SlideScene::items`] that show the same way.
    pub fn parts(&self, scene: &SlideScene, step: usize, ms: u32) -> Vec<(Range<usize>, Shown)> {
        let still = Shown::default();
        let now = self.at(step, ms);
        let mut out: Vec<(Range<usize>, Shown)> = Vec::new();
        let mut add = |range: Range<usize>, shown: Shown| match out.last_mut() {
            _ if range.is_empty() => {}
            // Shapes grow and turn each about its own middle.
            Some((last, s)) if *s == shown && s.is_simple() && last.end == range.start => {
                last.end = range.end
            }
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
}

/// The colors are resolved in [`Playback::of`].
fn plain(c: &Color) -> u32 {
    resolve_rgb(&Theme::default(), ColorMap::default(), c)
}
