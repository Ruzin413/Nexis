//! The presentation's Review tab.

use gpui::{Context, Div};

use super::Shell;

/// Whether the tab has a button that works: until then it is not shown.
pub(super) const READY: bool = false;

impl Shell {
    pub(super) fn slide_review_ribbon(&self, bar: Div, _: &mut Context<Self>) -> Div {
        bar
    }
}
