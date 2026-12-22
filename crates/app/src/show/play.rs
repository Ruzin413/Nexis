//! What the slide show shows at a moment: the slide, how far its animations
//! are and how far the change to it is. Time is given to every call, so all
//! of it can be tested without a window.

use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ed_model::slides::{LinkTarget, MoveDirection, Presentation, SlideId, TransitionKind};
use ed_render::{Item, Layer, Point, Scale};
use ed_slides::transitions_list::key_of;
use ed_slides::{Playback, Renderer, Shown, SlideScene, link_at, tint_items};
use ed_text::Shaper;

use super::{Nav, Step};

/// How one slide gives way to the next.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Fade,
    ThroughBlack,
    Push(MoveDirection),
    /// Pieces of pictures of both slides, by the transition's key.
    Pieces(String),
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
}

pub struct Play<S: Shaper> {
    pub pres: Presentation,
    pub renderer: Renderer<S>,
    nav: Nav,
    playback: Playback,
    step: usize,
    /// When the step began; `None` when it is shown as it ends.
    step_at: Option<Instant>,
    /// The slide's own time runs from here, not from the step.
    waits: bool,
    change: Option<Change>,
    changes: u64,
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
            waits: true,
            change: None,
            changes: u64::from(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.subsec_nanos()),
            ),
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
        let transition = self
            .current()
            .and_then(|id| self.pres.slide(id)?.transition.as_ref());
        let Some(t) = transition.filter(|_| !done && !self.still) else {
            return;
        };
        let effect = match &t.kind {
            TransitionKind::None => return,
            TransitionKind::Fade {
                through_black: true,
            } => Effect::ThroughBlack,
            TransitionKind::Push(d) => Effect::Push(*d),
            TransitionKind::Fade { .. } => Effect::Fade,
            kind => match key_of(kind) {
                Some(key) => Effect::Pieces(key),
                None => return,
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
        self.step_at = Some(now + long);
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
            self.step_at = Some(now + c.long);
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
        })
    }

    /// The slide that a change leaves behind, as it was left.
    pub fn left(&mut self, slide: SlideId) -> Moment {
        let clicks = self
            .pres
            .slide(slide)
            .map_or(0, |s| s.animation_steps().len().saturating_sub(1));
        Moment {
            slide,
            step: clicks,
            ms: LONG_AGO,
        }
    }

    /// The parts of a slide's drawing at a moment.
    pub fn parts(&mut self, m: Moment) -> Vec<(std::ops::Range<usize>, Shown)> {
        let Some(scene) = self.scene(m.slide) else {
            return Vec::new();
        };
        if Some(m.slide) == self.current() {
            return self.playback.parts(&scene, m.step, m.ms);
        }
        if self.plain {
            return Playback::default().parts(&scene, m.step, m.ms);
        }
        Playback::of(&self.pres, m.slide, &scene).parts(&scene, m.step, m.ms)
    }

    /// What a slide shows at a moment, in slide pixels.
    pub fn items(&mut self, m: Moment) -> Vec<Item> {
        let parts = self.parts(m);
        let Some(scene) = self.scene(m.slide) else {
            return Vec::new();
        };
        let mut all = Vec::new();
        for (range, shown) in parts {
            if shown.alpha <= 0.0 {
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
            let mut items = to.items(scene.items.get(range).unwrap_or_default());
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
            || self.moment(now).map_or(0, |m| m.ms) < self.playback.length(step);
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
            });
        }
        let next = self.nav.peek()?;
        Some(Moment {
            slide: *self.pres.slide_ids().get(next)?,
            step: 0,
            ms: LONG_AGO,
        })
    }

    /// Forward: ends a change under way, plays the next step, or goes to
    /// the next slide.
    pub fn next(&mut self, now: Instant) -> Step {
        if self.change(now).is_some() {
            self.change = None;
            self.step_at = Some(now);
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
        let shown = self.playback.at(m.step, m.ms);
        let hidden = |id| shown.get(&id).is_some_and(Option::is_none);
        link_at(&self.pres, m.slide, &scene, p, hidden)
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
    fn a_change_that_takes_no_time_is_over() {
        let (mut p, t) = show(|t| t.duration = 0);
        p.next(t);
        assert!(p.change(t).is_none() && !p.moving(t));
    }
}
