//! Scenarios: sets of values for the same cells, to compare what they give.

use super::{CellRange, CellRef};

/// The most cells of one scenario, as in Excel.
pub const MAX_SCENARIO_CELLS: usize = 32;
/// The most letters of a scenario's name and note.
pub const MAX_SCENARIO_TEXT: usize = 255;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Scenario {
    pub name: String,
    pub note: String,
    /// Who made it, as the file says.
    pub user: String,
    /// The cells it changes with what goes into them: numbers as formulas
    /// write them, or texts.
    pub cells: Vec<(CellRef, String)>,
    /// Cannot be changed, or seen, while the sheet is protected.
    pub locked: bool,
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Scenarios {
    pub list: Vec<Scenario>,
    /// The one shown last, by its place.
    pub shown: Option<usize>,
    /// The cells whose results a summary compares.
    pub results: Vec<CellRange>,
}

impl Scenarios {
    pub fn is_valid(&self) -> bool {
        let long = |s: &str| s.encode_utf16().count() > MAX_SCENARIO_TEXT;
        let name = |i: usize| self.list[i].name.to_lowercase();
        self.results.iter().all(CellRange::is_valid)
            && self.shown.is_none_or(|s| s < self.list.len())
            && self.list.iter().enumerate().all(|(i, s)| {
                !s.name.trim().is_empty()
                    && !long(&s.name)
                    && !long(&s.note)
                    && !s.cells.is_empty()
                    && s.cells.len() <= MAX_SCENARIO_CELLS
                    && s.cells
                        .iter()
                        .all(|(at, _)| CellRange::from(*at).is_valid())
                    && (0..i).all(|other| name(other) != name(i))
            })
    }

    /// Moves the cells with `cell`; what comes out empty goes.
    pub(crate) fn shift(
        &mut self,
        cell: impl Fn(CellRef) -> Option<CellRef>,
        range: impl Fn(&CellRange) -> Option<CellRange>,
    ) {
        self.results = self.results.iter().filter_map(range).collect();
        for s in &mut self.list {
            s.cells.retain_mut(|(at, _)| match cell(*at) {
                Some(to) => {
                    *at = to;
                    true
                }
                None => false,
            });
        }
        if self.list.iter().any(|s| s.cells.is_empty()) {
            self.list.retain(|s| !s.cells.is_empty());
            self.shown = None;
        }
    }
}
