//! What the slide show shows at a moment: the slide, how far its animations
//! are and how far the change to it is. Time is given to every call, so all
//! of it can be tested without a window.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ed_model::slides::{
    Crop, LinkTarget, MoveDirection, Presentation, ShapeId, ShapeKind, SlideId, TransitionKind,
    TransitionSound,
};
use ed_render::{Item, Layer, Point, Rect, Scale};
use ed_slides::morph::{By, Morph};
use ed_slides::transitions_list::key_of;
use ed_slides::{Due, Fired, Playback, Renderer, Shown, SlideScene, link_at, shape_at, tint_items};
use ed_text::Shaper;

use super::change::Part;
use super::{Nav, Step};

/// How one slide gives way to the next.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Fade,
    ThroughBlack,
    Push(MoveDirection),
    /// Pieces of pictures of both slides, by the transition's key.
    Pieces(String),
    /// What both slides have moves from one to the other.
    Morph(By),
}

/// Whether a transition is Morph, and how.
fn morphs(kind: &TransitionKind) -> Option<By> {
    By::of(&key_of(kind)?)
}

/// A change under way.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// The slide before, or `None` for a black screen.
    pub from: Option<SlideId>,
    pub effect: Effect,
    /// Another one for every change of a show.
    pub number: u64,
    at: Instant,
    long: Duration,
}

/// A slide at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub slide: SlideId,
    /// Steps of its animations: this one is under way.
    pub step: usize,
    /// Milliseconds into that step.
    pub ms: u32,
    /// Milliseconds since the slide came, for what clicks on shapes began.
    pub clock: u32,
}

pub struct Play<S: Shaper> {
    pub pres: Presentation,
    pub renderer: Renderer<S>,
    nav: Nav,
    playback: Playback,
    step: usize,
    /// When the step began; `None` when it is shown as it ends.
    step_at: Option<Instant>,
    /// When the slide came, and the clicks on its shapes that play effects.
    since: Instant,
    fired: Vec<Fired>,
    /// Those on the slide before.
    fired_before: Option<(SlideId, Vec<Fired>)>,
    /// The slide's own time runs from here, not from the step.
    waits: bool,
    change: Option<Change>,
    changes: u64,
    /// How many slides came so far, and whether the last one came back.
    visits: u64,
    back: bool,
    /// Plays no movement at all.
    pub still: bool,
    /// Shapes have no animations; the changes of slides stay.
    plain: bool,
    /// The slides' times do not count.
    pub by_hand: bool,
}

/// How long before a moment the end of every step is.
const LONG_AGO: u32 = u32::MAX;

impl<S: Shaper> Play<S> {
    #[cfg(test)]
    pub fn new(pres: Presentation, from: usize, shaper: S, now: Instant) -> Self {
        let nav = Nav::new(&pres, from);
        Self::of(pres, nav, shaper, now)
    }

    pub fn of(pres: Presentation, nav: Nav, shaper: S, now: Instant) -> Self {
        let (plain, by_hand) = (!pres.show.animation, !pres.show.timings);
        let mut play = Play {
            pres,
            renderer: Renderer::new(shaper),
            nav,
            playback: Playback::default(),
            step: 0,
            step_at: Some(now),
            since: now,
            fired: Vec::new(),
            fired_before: None,
            waits: true,
            change: None,
            changes: u64::from(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.subsec_nanos()),
            ),
            visits: 0,
            back: false,
            still: false,
            plain,
            by_hand,
        };
        play.enter(None, false, now);
        play
    }

    pub fn current(&self) -> Option<SlideId> {
        self.pres.slide_ids().get(self.nav.current()?).copied()
    }

    /// The slide's place in the presentation.
    pub fn at(&self) -> Option<usize> {
        self.nav.current()
    }

    /// The slide's number, and how many slides there are.
    pub fn place(&self) -> (usize, usize) {
        let all = self.pres.slide_ids().len();
        (self.nav.current().map_or(all, |i| i + 1), all)
    }

    pub fn scene(&mut self, slide: SlideId) -> Option<Rc<SlideScene>> {
        self.renderer.scene(&self.pres, slide)
    }

    /// Takes up the slide the show is now at, coming from `from`. With
    /// `done` everything on it is there already.
    fn enter(&mut self, from: Option<SlideId>, done: bool, now: Instant) {
        self.change = None;
        self.visits += 1;
        self.back = done;
        let fired = std::mem::take(&mut self.fired);
        self.fired_before = from.map(|id| (id, fired));
        self.since = now;
        self.playback = match self.current().filter(|_| !self.plain) {
            Some(id) => match self.scene(id) {
                Some(scene) => Playback::of(&self.pres, id, &scene),
                None => Playback::default(),
            },
            None => Playback::default(),
        };
        self.step = if done { self.playback.clicks() } else { 0 };
        self.step_at = (!done).then_some(now);
        self.waits = true;
        let change_of = |id: SlideId| self.pres.slide(id)?.transition.as_ref();
        let transition = match done {
            false => self.current().and_then(change_of),
            // Morph also goes back the way it came.
            true => from
                .filter(|id| self.pres.slide_index(*id) > self.nav.current())
                .and_then(change_of)
                .filter(|t| self.current().is_some() && morphs(&t.kind).is_some()),
        };
        let Some(t) = transition.filter(|_| !self.still) else {
            return;
        };
        let effect = match &t.kind {
            TransitionKind::None => return,
            TransitionKind::Fade {
                through_black: true,
            } => Effect::ThroughBlack,
            TransitionKind::Push(d) => Effect::Push(*d),
            TransitionKind::Fade { .. } => Effect::Fade,
            kind => match (morphs(kind), key_of(kind)) {
                (Some(by), _) => Effect::Morph(by),
                (None, Some(key)) => Effect::Pieces(key),
                (None, None) => return,
            },
        };
        // Damage in a file must not hold the show up.
        let long = Duration::from_millis(u64::from(t.duration.min(60_000)));
        self.changes += 1;
        self.change = Some(Change {
            from,
            effect,
            number: self.changes,
            at: now,
            long,
        });
        // The slide's own animations wait for it to be there.
        self.step_at = (!done).then_some(now + long);
    }

    /// The change under way and how much of it is done, 0 to 1.
    pub fn change(&self, now: Instant) -> Option<(&Change, f32)> {
        let c = self.change.as_ref()?;
        let done = now.saturating_duration_since(c.at).as_secs_f32() / c.long.as_secs_f32();
        (done < 1.0).then_some((c, done.max(0.0)))
    }

    /// The change starts only now: its pictures took their time.
    pub fn restart_change(&mut self, now: Instant) {
        if let Some(c) = &mut self.change {
            c.at = now;
            if !self.back {
                self.step_at = Some(now + c.long);
            }
        }
    }

    /// The slide shown, with its animations where they are.
    pub fn moment(&self, now: Instant) -> Option<Moment> {
        let ms = match self.step_at {
            Some(at) if !self.still => now
                .saturating_duration_since(at)
                .as_millis()
                .min(u128::from(LONG_AGO)) as u32,
            _ => LONG_AGO,
        };
        Some(Moment {
            slide: self.current()?,
            step: self.step,
            ms,
            clock: match self.still {
                true => LONG_AGO,
                false => self.clock(now),
            },
        })
    }

    fn clock(&self, now: Instant) -> u32 {
        let ms = now.saturating_duration_since(self.since).as_millis();
        ms.min(u128::from(LONG_AGO)) as u32
    }

    /// The slide that a change leaves behind, as it was left.
    pub fn left(&mut self, slide: SlideId) -> Moment {
        // One goes back only from where a slide begins.
        let clicks = self
            .pres
            .slide(slide)
            .map_or(0, |s| s.animation_steps().len().saturating_sub(1));
        Moment {
            slide,
            step: if self.back { 0 } else { clicks },
            ms: LONG_AGO,
            clock: LONG_AGO,
        }
    }

    /// The parts of a slide's drawing at a moment.
    pub fn parts(&mut self, m: Moment) -> Vec<(std::ops::Range<usize>, Shown)> {
        let Some(scene) = self.scene(m.slide) else {
            return Vec::new();
        };
        if Some(m.slide) == self.current() {
            let now = self
                .playback
                .after_clicks(m.step, m.ms, &self.fired, m.clock);
            return Playback::ranges(&scene, &now);
        }
        if self.plain {
            return Playback::default().parts(&scene, m.step, m.ms);
        }
        let fired = self.fired_before.iter().find(|f| f.0 == m.slide);
        let fired = fired.map_or(&[][..], |f| &f.1);
        let playback = Playback::of(&self.pres, m.slide, &scene);
        let now = playback.after_clicks(m.step, m.ms, fired, m.clock);
        Playback::ranges(&scene, &now)
    }

    /// The way from one slide to another as Morph goes it; `None` if they
    /// can only fade.
    pub fn morph(&mut self, old: Moment, new: Moment, by: By) -> Option<Morph> {
        let (a, b) = (self.there(old), self.there(new));
        let old_there = |id: ShapeId| a.get(&id).copied();
        let new_there = |id: ShapeId| b.get(&id).copied();
        Morph::new(
            &mut self.renderer,
            &self.pres,
            (old.slide, &old_there),
            (new.slide, &new_there),
            by,
        )
    }

    /// The shapes that show at a moment, and how far from their places.
    fn there(&mut self, m: Moment) -> HashMap<ShapeId, (f32, f32)> {
        let parts = self.parts(m);
        let Some(scene) = self.scene(m.slide) else {
            return HashMap::new();
        };
        let mut all = HashMap::new();
        for (id, range) in scene.parts.iter().filter(|p| !p.1.is_empty()) {
            let around = |p: &&(Range<usize>, Shown)| {
                p.0.start <= range.start && range.end <= p.0.end && p.1.alpha > 0.0
            };
            if let Some((_, shown)) = parts.iter().find(around) {
                all.insert(*id, (shown.dx, shown.dy));
            }
        }
        all
    }

    /// What a slide shows at a moment, in slide pixels.
    pub fn items(&mut self, m: Moment, part: Part) -> Vec<Item> {
        let parts = self.parts(m);
        let Some(scene) = self.scene(m.slide) else {
            return Vec::new();
        };
        let first = scene.parts.first().map_or(scene.items.len(), |p| p.1.start);
        let mut all = Vec::new();
        for (range, shown) in parts {
            let seen = match part {
                Part::All => range.clone(),
                Part::Ground => range.start..range.end.min(first),
                Part::Content => range.start.max(first)..range.end,
            };
            if shown.alpha <= 0.0 || seen.is_empty() {
                continue;
            }
            let id = scene.parts.iter().find(|p| p.1 == range).map(|p| p.0);
            let b = id.and_then(|id| scene.shape(id)).map(|b| b.bounds());
            let b = b.unwrap_or_default();
            let center = Point::new(b.x + b.w / 2.0, b.y + b.h / 2.0);
            // Shapes that stay wider or higher than they were are rare, and
            // only for the time of a transition are they not that.
            let s = (shown.sx * shown.sy).abs().sqrt();
            let to = Scale {
                s,
                dx: shown.dx + center.x * (1.0 - s),
                dy: shown.dy + center.y * (1.0 - s),
            };
            let mut items = to.items(scene.items.get(seen).unwrap_or_default());
            tint_items(&mut items, &shown.tints);
            if shown.turn != 0.0 {
                items = vec![Item::Rotated {
                    center: to.point(center),
                    degrees: shown.turn,
                    flip_h: false,
                    flip_v: false,
                    items,
                }];
            }
            if shown.alpha < 1.0 {
                items = vec![Item::Layer(Layer {
                    alpha: shown.alpha,
                    items,
                    ..Layer::default()
                })];
            }
            all.extend(items);
        }
        all
    }

    /// Whether something moves.
    pub fn moving(&self, now: Instant) -> bool {
        let step = self.step;
        let running = self.playback.is_endless(step)
            || self.moment(now).map_or(0, |m| m.ms) < self.playback.length(step)
            || {
                let clock = self.clock(now);
                self.fired.iter().any(|f| self.playback.is_moving(f, clock))
            };
        self.change(now).is_some() || (running && !self.still)
    }

    /// What comes next: the slide with one more step, or the next slide as
    /// it first appears.
    pub fn upcoming(&self) -> Option<Moment> {
        if self.step < self.playback.clicks() {
            return Some(Moment {
                slide: self.current()?,
                step: self.step + 1,
                ms: LONG_AGO,
                clock: LONG_AGO,
            });
        }
        let next = self.nav.peek()?;
        Some(Moment {
            slide: *self.pres.slide_ids().get(next)?,
            step: 0,
            ms: LONG_AGO,
            clock: LONG_AGO,
        })
    }

    /// Forward: ends a change under way, plays the next step, or goes to
    /// the next slide.
    pub fn next(&mut self, now: Instant) -> Step {
        if self.change(now).is_some() {
            self.change = None;
            if !self.back {
                self.step_at = Some(now);
            }
            return self.nav.here();
        }
        if self.step < self.playback.clicks() {
            self.step += 1;
            self.step_at = Some(now);
            self.waits = false;
            return self.nav.here();
        }
        let from = self.current();
        let step = self.nav.next();
        if step != Step::Close {
            self.enter(from, false, now);
        }
        step
    }

    /// Back: takes the last step away, or goes to the slide before as it
    /// was left.
    pub fn prev(&mut self, now: Instant) -> Step {
        if self.step > 0 {
            self.step -= 1;
            let step = self.step;
            self.fired.retain(|f| f.after <= step);
            self.step_at = None;
            self.change = None;
            self.waits = true;
            return self.nav.here();
        }
        let before = self.current();
        let step = self.nav.prev();
        if self.current() != before {
            self.enter(before, true, now);
        }
        step
    }

    pub fn first(&mut self, now: Instant) {
        let from = self.current();
        self.nav.first();
        self.enter(from, false, now);
    }

    pub fn last(&mut self, now: Instant) {
        let from = self.current();
        self.nav.last();
        self.enter(from, false, now);
    }

    /// Goes where a link leads. An address is not for the show to follow.
    pub fn follow(&mut self, target: &LinkTarget, now: Instant) -> Step {
        let from = self.current();
        match target {
            LinkTarget::Slide(id) => match self.pres.slide_index(*id) {
                Some(i) => self.nav.go_to(i),
                None => return self.nav.here(),
            },
            LinkTarget::NextSlide => {
                self.nav.next();
            }
            LinkTarget::PreviousSlide => {
                self.nav.prev();
            }
            LinkTarget::FirstSlide => {
                self.nav.first();
            }
            LinkTarget::LastSlide => {
                self.nav.last();
            }
            LinkTarget::EndShow => return Step::Close,
            LinkTarget::Url(_) | LinkTarget::File(_) | LinkTarget::Other(_) => {
                return self.nav.here();
            }
        }
        self.enter(from, false, now);
        self.nav.here()
    }

    /// The link at `p`, in slide pixels.
    pub fn link(&mut self, p: Point, now: Instant) -> Option<LinkTarget> {
        let m = self.moment(now)?;
        let scene = self.scene(m.slide)?;
        let shown = self.shapes(m);
        let hidden = |id| shown.get(&id).is_some_and(Option::is_none);
        link_at(&self.pres, m.slide, &scene, p, hidden)
    }

    /// How the animated shapes of the slide the show is at are.
    fn shapes(&self, m: Moment) -> HashMap<ShapeId, Option<Shown>> {
        self.playback
            .after_clicks(m.step, m.ms, &self.fired, m.clock)
    }

    /// The shape at `p`, in slide pixels, that plays effects when clicked:
    /// its place in the slide's list of them.
    pub fn trigger(&mut self, p: Point, now: Instant) -> Option<usize> {
        self.playback.triggers().next()?;
        let m = self.moment(now)?;
        let scene = self.scene(m.slide)?;
        let shown = self.shapes(m);
        let hidden = |id| shown.get(&id).is_some_and(Option::is_none);
        let place = |id| self.playback.triggers().position(|t| t.0 == id);
        place(shape_at(&scene, p, hidden, |id| place(id).is_some())?)
    }

    /// Plays what comes next on a click on a trigger, and after the last of
    /// it begins again.
    pub fn fire(&mut self, trigger: usize, now: Instant) -> Step {
        let count = self.playback.triggers().nth(trigger).map_or(0, |t| t.1);
        let own = self.fired.iter().filter(|f| f.trigger == trigger);
        let mut step = own.map(|f| f.step + 1).max().unwrap_or(0);
        if step >= count {
            step = 0;
            self.fired.retain(|f| f.trigger != trigger);
        }
        for f in self.fired.iter_mut().filter(|f| f.trigger == trigger) {
            f.over = true;
        }
        self.fired.push(Fired {
            trigger,
            step,
            after: self.step,
            at: self.clock(now),
            over: false,
        });
        self.nav.here()
    }

    /// What is to be done with videos and sounds by now, and which slide it
    /// is, with a number for this time that it came.
    pub fn calls(&self, now: Instant) -> Option<((SlideId, u64), Vec<Due>)> {
        let m = self.moment(now)?;
        let due = match self.change(now) {
            Some(_) => Vec::new(),
            None => self.playback.calls(m.step, m.ms, &self.fired, m.clock),
        };
        Some(((m.slide, self.visits), due))
    }

    /// The sound the slide came with.
    pub fn sound(&self) -> Option<&TransitionSound> {
        let slide = self.pres.slide(self.current().filter(|_| !self.back)?)?;
        slide.transition.as_ref()?.sound.as_ref()
    }

    /// The videos and sounds of a slide: where each is in the drawing and on
    /// the slide, and how its picture is cropped.
    pub fn clips_of(&mut self, slide: SlideId) -> Vec<(ShapeId, Range<usize>, Rect, Crop)> {
        let Some(s) = self.pres.slide(slide) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for s in &s.shapes {
            s.visit(&mut |s| {
                if let ShapeKind::Picture(p) = &s.kind
                    && p.clip.is_some()
                {
                    found.push((s.id, p.crop));
                }
            });
        }
        if found.is_empty() {
            return Vec::new();
        }
        let Some(scene) = self.scene(slide) else {
            return Vec::new();
        };
        let place = |(id, crop): (ShapeId, Crop)| {
            let part = scene.parts.iter().find(|p| p.0 == id)?;
            Some((id, part.1.clone(), scene.shape(id)?.frame, crop))
        };
        let mut all: Vec<_> = found.into_iter().filter_map(place).collect();
        all.sort_by_key(|c| c.1.start);
        all
    }

    /// The video or sound at `p`, in slide pixels.
    pub fn clip_at(&mut self, p: Point, now: Instant) -> Option<ShapeId> {
        let m = self.moment(now)?;
        let all = self.clips_of(m.slide);
        if all.is_empty() {
            return None;
        }
        let scene = self.scene(m.slide)?;
        let shown = self.shapes(m);
        let hidden = |id| shown.get(&id).is_some_and(Option::is_none);
        shape_at(&scene, p, hidden, |id| all.iter().any(|c| c.0 == id))
    }

    /// Whether a click of the mouse moves on from here.
    pub fn moves_on_click(&self) -> bool {
        let t = self
            .current()
            .and_then(|id| self.pres.slide(id)?.transition.as_ref());
        self.step < self.playback.clicks() || t.is_none_or(|t| t.on_click)
    }

    /// How long until the show goes on by itself, if it does: the slide's
    /// time first, then as long as each step takes.
    pub fn goes_on_after(&self) -> Option<Duration> {
        if self.by_hand {
            return None;
        }
        let t = self
            .current()
            .and_then(|id| self.pres.slide(id)?.transition.as_ref())?;
        let after = u64::from(t.after?);
        let step = u64::from(self.playback.length(self.step));
        let change = self.change.as_ref().map_or(Duration::ZERO, |c| c.long);
        let wait = if self.waits { after.max(step) } else { step };
        // A slide with no time at all still shows for a moment.
        Some(change + Duration::from_millis(wait.max(30)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::history::Document;
    use ed_model::slide_ops::SlideOp;
    use ed_model::slides::*;
    use ed_text::FakeShaper;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Three slides. The second fades in within 400 ms and has two boxes:
    /// one that comes on a click, taking 500 ms, and one with it that goes.
    fn show(change: impl Fn(&mut Transition)) -> (Play<FakeShaper>, Instant) {
        let (mut p, _) = ed_pptx::blank().unwrap();
        let layout = *p.layouts.keys().next().unwrap();
        for i in 1..3 {
            let op = p.add_slide(layout, i).unwrap();
            p.apply(&op).unwrap();
        }
        let slide = p.slide_ids()[1];
        let mut animations = Vec::new();
        for (i, kind) in [AnimationKind::Entrance, AnimationKind::Exit]
            .into_iter()
            .enumerate()
        {
            let id = p.new_shape_id();
            let t = Transform::new(0, 0, 952_500, 952_500);
            let mut shape = Shape::geometry(id, t, Geometry::Rect);
            shape.fill = Some(Fill::Solid(ed_model::doc::Color::Rgb(0xFF0000)));
            shape.link = Some(ShapeLink::new(LinkTarget::LastSlide));
            let index = p.slide(slide).unwrap().shapes.len();
            p.apply(&SlideOp::InsertShape {
                slide,
                index,
                shape: Box::new(shape),
            })
            .unwrap();
            let mut a = Animation::new(id, AnimationEffect::Fade, kind);
            if i == 1 {
                a.start = AnimationStart::WithPrevious;
            }
            animations.push(a);
        }
        p.apply(&SlideOp::SetAnimations { slide, animations })
            .unwrap();
        let mut t = Transition::new(TransitionKind::Fade {
            through_black: false,
        });
        t.duration = 400;
        change(&mut t);
        p.apply(&SlideOp::SetTransition {
            slide,
            transition: Some(t),
        })
        .unwrap();
        let now = Instant::now();
        (Play::new(p, 0, FakeShaper, now), now)
    }

    #[test]
    fn a_slide_fades_in_then_its_steps_play() {
        let (mut p, t) = show(|_| {});
        let ids = p.pres.slide_ids().to_vec();
        assert!(!p.moving(t));
        p.next(t);
        let (c, k) = p.change(t + ms(100)).unwrap();
        assert_eq!(
            (c.from, c.effect.clone(), k),
            (Some(ids[0]), Effect::Fade, 0.25)
        );
        assert!(p.moving(t + ms(399)) && !p.moving(t + ms(400)));
        // One box waits for its click.
        let shown = |p: &mut Play<FakeShaper>, at| {
            let m = p.moment(at).unwrap();
            let parts = p.parts(m);
            parts.iter().map(|x| x.1.alpha).collect::<Vec<_>>()
        };
        // What is under it and the box that goes later are there; of the
        // box itself, between them, nothing is.
        assert_eq!(shown(&mut p, t + ms(500)), [1.0, 1.0]);
        let scene = p.scene(ids[1]).unwrap();
        let m = p.moment(t + ms(500)).unwrap();
        let there: Vec<_> = p.parts(m).into_iter().map(|x| x.0).collect();
        let n = scene.parts.len();
        let (waits, goes) = (scene.parts[n - 2].1.clone(), scene.parts[n - 1].1.clone());
        assert!(!waits.is_empty());
        assert_eq!(there, [0..waits.start, goes]);
        let t = t + ms(1000);
        assert_eq!(p.next(t), Step::Slide(1));
        assert_eq!(shown(&mut p, t + ms(125)), [1.0, 0.25, 0.75]);
        assert!(p.moving(t + ms(499)) && !p.moving(t + ms(500)));
        // Then the next slide, and back to this one as it was left.
        let t = t + ms(500);
        assert_eq!(p.next(t), Step::Slide(2));
        assert!(!p.moving(t));
        assert_eq!(p.prev(t), Step::Slide(1));
        assert!(!p.moving(t));
        assert_eq!(p.moment(t).unwrap().step, 1);
        assert_eq!(p.prev(t), Step::Slide(1));
        assert_eq!(p.moment(t).unwrap().step, 0);
        assert_eq!(p.prev(t), Step::Slide(0));
    }

    #[test]
    fn a_click_ends_a_change_under_way() {
        let (mut p, t) = show(|_| {});
        p.next(t);
        assert_eq!(p.next(t + ms(50)), Step::Slide(1));
        assert!(p.change(t + ms(50)).is_none());
        assert_eq!(p.moment(t + ms(50)).unwrap().step, 0);
        assert_eq!(p.upcoming().unwrap().step, 1);
    }

    #[test]
    fn the_show_goes_on_by_itself_where_the_slide_says_so() {
        let (mut p, t) = show(|t| {
            t.after = Some(2000);
            t.on_click = false;
        });
        assert_eq!(p.goes_on_after(), None);
        assert!(p.moves_on_click());
        p.next(t);
        // The fade, then two seconds.
        assert_eq!(p.goes_on_after(), Some(ms(2400)));
        // There is a step left for a click.
        assert!(p.moves_on_click());
        let t = t + ms(2400);
        p.next(t);
        assert_eq!(p.goes_on_after(), Some(ms(900)));
        assert!(!p.moves_on_click());
        let t = t + ms(900);
        p.next(t);
        assert_eq!(p.moment(t).unwrap().slide, p.pres.slide_ids()[2]);
        assert_eq!(p.goes_on_after(), None);
        // Back on the slide, there is its whole time to look at it.
        p.prev(t);
        assert_eq!(p.goes_on_after(), Some(ms(2000)));
        p.prev(t);
        assert_eq!(p.moment(t).unwrap().step, 0);
        assert_eq!(p.goes_on_after(), Some(ms(2000)));
    }

    #[test]
    fn links_lead_on_and_hidden_shapes_have_none() {
        let (mut p, t) = show(|_| {});
        p.next(t);
        let t = t + ms(400);
        let on_box = Point::new(50.0, 50.0);
        assert_eq!(p.link(on_box, t), Some(LinkTarget::LastSlide));
        assert_eq!(p.link(Point::new(500.0, 700.0), t), None);
        assert_eq!(p.follow(&LinkTarget::LastSlide, t), Step::Slide(2));
        let first = LinkTarget::Slide(p.pres.slide_ids()[0]);
        assert_eq!(p.follow(&first, t), Step::Slide(0));
        assert_eq!(p.follow(&LinkTarget::EndShow, t), Step::Close);
        let web = LinkTarget::Url("https://example.com".into());
        assert_eq!(p.follow(&web, t), Step::Slide(0));
    }

    #[test]
    fn a_click_on_a_shape_plays_its_own_effects() {
        let (mut p, t) = show(|t| t.duration = 0);
        let slide = p.pres.slide_ids()[1];
        // The first box shows by itself; a click on it lets the second go,
        // another one lets it come back.
        let (button, other) = {
            let shapes = &p.pres.slide(slide).unwrap().shapes;
            let n = shapes.len();
            (shapes[n - 2].id, shapes[n - 1].id)
        };
        let effect = |kind| Animation {
            trigger: Some(button),
            ..Animation::new(other, AnimationEffect::Fade, kind)
        };
        let animations = vec![effect(AnimationKind::Exit), effect(AnimationKind::Entrance)];
        p.pres
            .apply(&SlideOp::SetAnimations { slide, animations })
            .unwrap();
        // The second is behind it no longer.
        let index = p.pres.slide(slide).unwrap().shape_index(button).unwrap();
        p.pres
            .apply(&SlideOp::SetTransform {
                slide,
                shape: button,
                transform: Some(Transform::new(2_857_500, 0, 952_500, 952_500)),
            })
            .unwrap();
        assert!(index > 0);
        p.next(t);
        let shown = |p: &Play<FakeShaper>, at| {
            let m = p.moment(at).unwrap();
            p.shapes(m)[&other].map(|s| s.alpha)
        };
        assert_eq!(p.playback.clicks(), 0);
        assert_eq!(shown(&p, t), Some(1.0));
        assert_eq!(p.trigger(Point::new(50.0, 50.0), t), None);
        let at = p.trigger(Point::new(350.0, 50.0), t).unwrap();
        let t = t + ms(3000);
        assert!(!p.moving(t));
        assert_eq!(p.fire(at, t), Step::Slide(1));
        assert_eq!(shown(&p, t + ms(125)), Some(0.75));
        assert!(p.moving(t + ms(499)) && !p.moving(t + ms(500)));
        assert_eq!(shown(&p, t + ms(500)), None);
        // A click before it is gone ends that at once.
        let t = t + ms(200);
        p.fire(at, t);
        assert_eq!(shown(&p, t), Some(0.0));
        assert_eq!(shown(&p, t + ms(125)), Some(0.25));
        assert_eq!(shown(&p, t + ms(500)), Some(1.0));
        // Then all of it again.
        let t = t + ms(700);
        p.fire(at, t);
        assert_eq!(shown(&p, t + ms(250)), Some(0.5));
        // The next slide, which leaves this one as it was.
        let t = t + ms(1000);
        assert_eq!(p.next(t), Step::Slide(2));
        let left = p.left(slide);
        let gone = p.scene(slide).unwrap();
        let range = &gone.parts.iter().find(|x| x.0 == other).unwrap().1;
        assert!(p.parts(left).iter().all(|x| !x.0.contains(&range.start)));
    }

    #[test]
    fn morph_goes_back_the_way_it_came() {
        let (mut p, t) = show(|t| {
            t.kind = ed_slides::transitions_list::kind_of("morph option=byWord");
        });
        let ids = p.pres.slide_ids().to_vec();
        p.next(t);
        let change = p.change(t + ms(100)).unwrap().0.clone();
        assert_eq!(change.effect, Effect::Morph(By::Word));
        assert_eq!(change.from, Some(ids[0]));
        let (old, new) = (p.left(ids[0]), p.moment(t).unwrap());
        assert!(p.morph(old, new, By::Word).is_some());
        // Of the two boxes only the one that shows already is there.
        assert_eq!(p.there(new).len(), 1);
        let t = t + ms(400);
        assert_eq!(p.prev(t), Step::Slide(0));
        let change = p.change(t + ms(100)).unwrap().0.clone();
        assert_eq!(change.effect, Effect::Morph(By::Word));
        assert_eq!(change.from, Some(ids[1]));
        let old = p.left(ids[1]);
        assert_eq!((old.step, p.there(old).len()), (0, 1));
        p.restart_change(t + ms(50));
        assert!(p.moving(t + ms(449)) && !p.moving(t + ms(450)));
        // A click ends it, and nothing plays again.
        p.next(t);
        assert_eq!(p.next(t), Step::Slide(1));
        p.prev(t + ms(400));
        assert_eq!(p.next(t + ms(410)), Step::Slide(0));
        assert!(!p.moving(t + ms(410)));
        // The other changes are not shown on the way back.
        let (mut p, t) = show(|_| {});
        p.next(t);
        p.prev(t + ms(400));
        assert!(p.change(t + ms(400)).is_none());
    }

    #[test]
    fn a_change_that_takes_no_time_is_over() {
        let (mut p, t) = show(|t| t.duration = 0);
        p.next(t);
        assert!(p.change(t).is_none() && !p.moving(t));
    }
}
