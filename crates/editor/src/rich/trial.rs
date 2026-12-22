//! Showing what a change would look like before it is chosen: the mouse on an
//! entry of a list, or a dialog that is open.

use ed_model::doc::CharFormat;
use ed_model::history::History;
use ed_text::Shaper;

use super::core::Core;
use super::{DocEditor, Selection};

/// What comes back when the trial is over.
pub(super) struct Trial<S: Shaper> {
    /// The steps before it. Those of the trial are in a history of their own,
    /// so undo and redo never see them.
    history: History<Core<S>>,
    sel: Selection,
    pending: Option<CharFormat>,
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
        });
        f(self);
    }

    /// Takes back what [`Self::try_out`] did. Returns false when there was
    /// nothing.
    pub fn end_trial(&mut self) -> bool {
        let Some(trial) = self.trial.take() else {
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
