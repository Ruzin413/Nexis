//! The tab of a sheet: its color, and whether it is there at all.

/// How a sheet appears among the tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct SheetTab {
    pub state: SheetState,
    /// `None` for a tab without a color of its own.
    pub color: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum SheetState {
    #[default]
    Shown,
    Hidden,
    /// Hidden by a program: Excel does not offer to show it again.
    VeryHidden,
}

impl SheetTab {
    pub fn is_shown(&self) -> bool {
        self.state == SheetState::Shown
    }
}
