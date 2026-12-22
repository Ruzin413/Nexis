//! How the user has the window set up: a folded ribbon, a wide side pane.
//! Unlike the settings nobody is asked about these; the app keeps them, with
//! the colours, fonts and symbols used last.

use gpui::{App, Global};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Habits {
    /// Only the tabs of the ribbon are shown.
    pub ribbon_folded: bool,
    /// Width of the panes and the chat on the right.
    pub side_width: f32,
}

impl Default for Habits {
    fn default() -> Self {
        Self {
            ribbon_folded: false,
            side_width: 340.,
        }
    }
}

impl Global for Habits {}

pub fn habits(cx: &App) -> Habits {
    cx.try_global().copied().unwrap_or_default()
}

pub(crate) fn change(change: impl FnOnce(&mut Habits), cx: &mut App) {
    let mut next = habits(cx);
    change(&mut next);
    if next != habits(cx) {
        cx.set_global(next);
    }
}
