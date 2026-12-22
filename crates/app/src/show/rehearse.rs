//! Practicing a show: a clock that keeps how long each slide was there.

use std::time::{Duration, Instant};

use ed_model::slides::SlideId;

#[derive(Debug)]
pub struct Rehearsal {
    /// The slides seen, in the order of their first time.
    times: Vec<(SlideId, Duration)>,
    now: Option<SlideId>,
    /// What this slide had before `since`.
    before: Duration,
    /// `None` while the clock is held.
    since: Option<Instant>,
}

impl Rehearsal {
    pub fn new(slide: Option<SlideId>, now: Instant) -> Self {
        Rehearsal {
            times: Vec::new(),
            now: slide,
            before: Duration::ZERO,
            since: Some(now),
        }
    }

    /// How long the slide has been there.
    pub fn slide(&self, now: Instant) -> Duration {
        let on = |t: Instant| now.saturating_duration_since(t);
        self.before + self.since.map_or(Duration::ZERO, on)
    }

    pub fn total(&self, now: Instant) -> Duration {
        let of = |t: &(SlideId, Duration)| match Some(t.0) == self.now {
            true => Duration::ZERO,
            false => t.1,
        };
        let others: Duration = self.times.iter().map(of).sum();
        let here = self.now.map_or(Duration::ZERO, |_| self.slide(now));
        others + here
    }

    /// The show is at this slide now. Coming back to one gives it a new time.
    pub fn enter(&mut self, slide: Option<SlideId>, now: Instant) {
        if slide == self.now {
            return;
        }
        self.keep(now);
        self.now = slide;
        self.before = Duration::ZERO;
        self.since = Some(now);
    }

    fn keep(&mut self, now: Instant) {
        let Some(slide) = self.now else { return };
        let time = self.slide(now);
        match self.times.iter_mut().find(|t| t.0 == slide) {
            Some(t) => t.1 = time,
            None => self.times.push((slide, time)),
        }
    }

    pub fn is_held(&self) -> bool {
        self.since.is_none()
    }

    pub fn hold(&mut self, held: bool, now: Instant) {
        if held == self.is_held() {
            return;
        }
        self.before = self.slide(now);
        self.since = (!held).then_some(now);
    }

    /// The slide's time begins again.
    pub fn again(&mut self, now: Instant) {
        self.before = Duration::ZERO;
        self.since = Some(now);
    }

    /// The times of all slides seen, in milliseconds.
    pub fn finish(mut self, now: Instant) -> Vec<(SlideId, u32)> {
        self.keep(now);
        let ms = |d: Duration| d.as_millis().min(24 * 3_600_000) as u32;
        self.times.into_iter().map(|t| (t.0, ms(t.1))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_slide_gets_the_time_it_was_there() {
        let t = Instant::now();
        let s = |n: u64| t + Duration::from_secs(n);
        let (a, b) = (SlideId(1), SlideId(2));
        let mut r = Rehearsal::new(Some(a), t);
        r.enter(Some(b), s(5));
        // Held for ten seconds in the middle.
        r.hold(true, s(7));
        assert_eq!(r.slide(s(12)), Duration::from_secs(2));
        r.hold(false, s(17));
        assert_eq!(r.slide(s(18)), Duration::from_secs(3));
        assert_eq!(r.total(s(18)), Duration::from_secs(8));
        // Back at the first: its time is a new one.
        r.enter(Some(a), s(20));
        assert_eq!(r.total(s(21)), Duration::from_secs(6));
        r.again(s(22));
        r.enter(None, s(23));
        assert_eq!(r.total(s(60)), Duration::from_secs(6));
        assert_eq!(r.finish(s(60)), [(a, 1_000), (b, 5_000)]);
    }
}
