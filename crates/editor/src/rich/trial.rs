//! Showing what a change would look like before it is chosen: the mouse on an
//! entry of a list, or a dialog that is open.

use ed_model::doc::CharFormat;
use ed_model::history::History;
use ed_text::Shaper;

use super::core::Core;
use super::{DocEditor, Selection, ViewPlace};

/// What comes back when the trial is over.
pub(super) struct Trial<S: Shaper> {
    /// The steps before it. Those of the trial are in a history of their own,
    /// so undo and redo never see them.
    history: History<Core<S>>,
    sel: Selection,
    pending: Option<CharFormat>,
    /// What was in view: other lines and pages may have moved it.
    place: ViewPlace,
}

impl<S: Shaper> DocEditor<S> {
    /// Makes the changes of `f` to be looked at only, instead of those of an
    /// earlier trial.
    pub fn try_out(&mut self, f: impl FnOnce(&mut Self)) {
        self.end_trial();
        let history = std::mem::take(&mut self.history);
        self.trial = Some(Trial {
            history,
            sel: self.core.sel,
            pending: self.core.pending.clone(),
            place: self.view_place(),
        });
        f(self);
    }

    /// Takes back what [`Self::try_out`] did. Returns false when there was
    /// nothing.
    pub fn end_trial(&mut self) -> bool {
        let Some(mut trial) = self.trial.take() else {
            return false;
        };
        let mut undone = false;
        while self.history.undo(&mut self.core).unwrap_or(false) {
            undone = true;
        }
        self.changes += u64::from(undone);
        self.history = trial.history;
        self.core.sel = trial.sel;
        self.core.pending = trial.pending;
        if undone {
            self.swap_scroll(&mut trial.place);
        }
        true
    }

    pub fn is_trial(&self) -> bool {
        self.trial.is_some()
    }

    /// The steps the user made, also while something is tried out.
    pub(super) fn steps(&self) -> &History<Core<S>> {
        match &self.trial {
            Some(t) => &t.history,
            None => &self.history,
        }
    }
}

#[cfg(test)]
mod tests {
    use ed_model::doc::{ParaProp, Pos};

    use super::super::columns_tests::text;

    #[test]
    fn the_same_text_is_in_view_after_a_trial() {
        let mut e = text(400);
        e.set_viewport(600.0);
        let body = e.doc().body().to_vec();
        e.select_range(Pos::new(body[0], 0), Pos::new(body[399], 0));
        // That went to its end.
        e.scroll_by(-1e6);
        e.scroll_by(3000.0);
        e.lay_out_all();
        let seen = e.scroll_offset();
        assert!((2000.0..4000.0).contains(&seen), "{seen}");
        e.try_out(|e| e.set_paragraph(vec![ParaProp::SpaceAfter(Some(600))]));
        e.scroll_by(5000.0);
        e.lay_out_all();
        assert!(e.scroll_offset() > seen + 1000.0);
        assert!(e.end_trial());
        e.lay_out_all();
        assert!((e.scroll_offset() - seen).abs() < 0.5);
    }
}
