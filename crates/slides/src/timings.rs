//! How the show of a presentation is set up, and how long its slides stay.

use ed_model::slide_ops::SlideOp;
use ed_model::slides::{CustomShow, ShowSettings, SlideError, SlideId, Transition, TransitionKind};
use ed_text::Shaper;

use crate::SlideEditor;

impl<S: Shaper> SlideEditor<S> {
    pub fn set_show(&mut self, label: &str, to: ShowSettings) -> Result<(), SlideError> {
        if to == self.presentation().show {
            return Ok(());
        }
        self.change(label, vec![SlideOp::SetShow(Box::new(to))])
    }

    /// Adds a custom show, or puts it in the place of the one with its id.
    pub fn keep_custom_show(&mut self, show: CustomShow) -> Result<(), SlideError> {
        let mut to = self.presentation().show.clone();
        match to.shows.iter_mut().find(|s| s.id == show.id) {
            Some(old) => *old = show,
            None => to.shows.push(show),
        }
        self.set_show("Custom Show", to)
    }

    pub fn delete_custom_show(&mut self, id: u32) -> Result<(), SlideError> {
        let mut to = self.presentation().show.clone();
        to.shows.retain(|s| s.id != id);
        if to.range == ed_model::slides::ShowRange::Custom(id) {
            to.range = Default::default();
        }
        self.set_show("Delete Custom Show", to)
    }

    /// Whether a slide has a time after which the show goes on.
    pub fn has_timings(&self) -> bool {
        let p = self.presentation();
        let after = |id: &SlideId| p.slide(*id)?.transition.as_ref()?.after;
        p.slide_ids().iter().any(|id| after(id).is_some())
    }

    /// Gives slides the milliseconds they stay, and has the show use them.
    pub fn set_timings(&mut self, times: &[(SlideId, u32)]) -> Result<(), SlideError> {
        let ops = self.timings(times);
        self.change("Slide Timings", ops)
    }

    pub(crate) fn timings(&self, times: &[(SlideId, u32)]) -> Vec<SlideOp> {
        let times = times.iter().map(|(id, ms)| (*id, Some(*ms)));
        let mut ops = self.timing_ops(times);
        let show = &self.presentation().show;
        if !show.timings {
            let timings = true;
            let to = ShowSettings {
                timings,
                ..show.clone()
            };
            ops.push(SlideOp::SetShow(Box::new(to)));
        }
        ops
    }

    pub fn clear_timings(&mut self) -> Result<(), SlideError> {
        let all = self.presentation().slide_ids().to_vec();
        let ops = self.timing_ops(all.into_iter().map(|id| (id, None)));
        self.change("Clear Timings", ops)
    }

    fn timing_ops(&self, times: impl Iterator<Item = (SlideId, Option<u32>)>) -> Vec<SlideOp> {
        let p = self.presentation();
        let op = |(slide, after): (SlideId, Option<u32>)| {
            let old = &p.slide(slide)?.transition;
            let mut t = old
                .clone()
                .unwrap_or_else(|| Transition::new(TransitionKind::None));
            t.after = after;
            let plain = t.kind == TransitionKind::None && t.on_click && after.is_none();
            let transition = (!plain).then_some(t);
            (transition != *old).then_some(SlideOp::SetTransition { slide, transition })
        };
        times.filter_map(op).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::slides::ShowRange;
    use ed_text::FakeShaper;

    fn editor() -> SlideEditor<FakeShaper> {
        let mut e = SlideEditor::new(FakeShaper, ed_pptx::blank().unwrap().0);
        e.duplicate_slide().unwrap();
        e
    }

    #[test]
    fn rehearsed_times_are_one_step_to_undo() {
        let mut e = editor();
        let ids = e.presentation().slide_ids().to_vec();
        let off = ShowSettings {
            timings: false,
            ..Default::default()
        };
        e.set_show("Set Up Show", off).unwrap();
        assert!(!e.has_timings());
        e.set_timings(&[(ids[0], 1_500), (ids[1], 2_000)]).unwrap();
        let after = |e: &SlideEditor<FakeShaper>, i: usize| {
            let s = e.presentation().slide(ids[i]).unwrap();
            s.transition.as_ref().and_then(|t| t.after)
        };
        assert_eq!((after(&e, 0), after(&e, 1)), (Some(1_500), Some(2_000)));
        assert!(e.has_timings() && e.presentation().show.timings);
        e.undo();
        assert!(!e.has_timings() && !e.presentation().show.timings);
        e.redo();
        e.clear_timings().unwrap();
        assert!(!e.has_timings());
        // Nothing is left of a transition that only said the time.
        assert_eq!(e.presentation().slide(ids[0]).unwrap().transition, None);
    }

    #[test]
    fn a_deleted_custom_show_is_no_longer_the_one_shown() {
        let mut e = editor();
        let ids = e.presentation().slide_ids().to_vec();
        let show = CustomShow {
            id: 0,
            name: "छोटो".into(),
            slides: vec![ids[1], ids[0], ids[1]],
        };
        e.keep_custom_show(show).unwrap();
        assert_eq!(e.presentation().show_order(ShowRange::Custom(0)), [1, 0, 1]);
        let mut to = e.presentation().show.clone();
        to.range = ShowRange::Custom(0);
        e.set_show("Set Up Show", to).unwrap();
        e.delete_custom_show(0).unwrap();
        assert_eq!(e.presentation().show, ShowSettings::default());
        e.undo();
        assert_eq!(e.presentation().show.range, ShowRange::Custom(0));
        assert_eq!(e.presentation().show.shows[0].name, "छोटो");
    }
}
