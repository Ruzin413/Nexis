//! Changes to the groups of rows and columns.

use super::{Axis, SheetOp};
use crate::sheet::{LineGroup, Lines, MAX_LEVEL, Outline, OutlineAxis, Sheet, SheetPart};

/// What happens to the groups of the rows, or of the columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineChange {
    /// Puts lines into one more group.
    Group {
        first: u32,
        last: u32,
    },
    /// Takes lines out of their innermost group.
    Ungroup {
        first: u32,
        last: u32,
    },
    Fold(LineGroup, bool),
    /// Shows the lines that are in fewer groups than this, as the numbered
    /// buttons do.
    Level(u8),
    /// Whether the totals stand after their groups.
    After(bool),
    /// Takes all groups away.
    Clear,
}

struct State {
    groups: OutlineAxis,
    hidden: Lines,
}

impl Sheet {
    pub fn outline_axis(&self, axis: Axis) -> &OutlineAxis {
        match axis {
            Axis::Rows => &self.outline.rows,
            Axis::Cols => &self.outline.cols,
        }
    }

    /// Whether none of the lines of a group shows.
    pub fn is_folded(&self, axis: Axis, g: LineGroup) -> bool {
        let hidden = match axis {
            Axis::Rows => &self.hidden_rows,
            Axis::Cols => &self.hidden_cols,
        };
        hidden.next_free(g.first) > g.last
    }
}

impl State {
    fn fold(&mut self, g: LineGroup, folded: bool) {
        let button = self.groups.button(g);
        if let Some(b) = button {
            self.groups.folded.set(b, b, folded.then_some(()));
        }
        self.hidden.set(g.first, g.last, folded.then_some(()));
        if folded {
            return;
        }
        // The folded groups inside stay folded.
        let marks: Vec<_> = self.groups.folded.runs().to_vec();
        for r in marks {
            for line in r.first.max(g.first)..=r.last.min(g.last) {
                let (beside, own) = match self.groups.after {
                    true => (line.checked_sub(1), self.groups.level(line)),
                    false => (line.checked_add(1), self.groups.level(line)),
                };
                let inner = beside.and_then(|l| self.groups.group_at(l, own + 1));
                if let Some(inner) = inner {
                    self.hidden.set(inner.first, inner.last, Some(()));
                }
            }
        }
    }

    fn is_folded(&self, g: LineGroup) -> bool {
        self.hidden.next_free(g.first) > g.last
    }

    /// The groups that are folded, the outer ones first.
    fn folded(&self) -> Vec<LineGroup> {
        let all = self.groups.groups().into_iter().flatten();
        all.filter(|g| self.is_folded(*g)).collect()
    }

    /// Leaves marks only beside folded groups.
    fn mark(&mut self, folded: &[LineGroup]) {
        let mut lines: Vec<u32> = folded
            .iter()
            .filter_map(|g| self.groups.button(*g))
            .collect();
        lines.sort_unstable();
        lines.dedup();
        self.groups.folded = Lines::default();
        for line in lines {
            self.groups.folded.push(line, line, ());
        }
    }
}

/// The steps of a change, none if it changes nothing.
pub fn change_outline(
    s: &Sheet,
    sheet: usize,
    axis: Axis,
    change: OutlineChange,
) -> Result<Vec<SheetOp>, &'static str> {
    let old_hidden = match axis {
        Axis::Rows => &s.hidden_rows,
        Axis::Cols => &s.hidden_cols,
    };
    let mut state = State {
        groups: s.outline_axis(axis).clone(),
        hidden: old_hidden.clone(),
    };
    match change {
        OutlineChange::Group { first, last } => {
            // The line after the group bears its button.
            if first > last || last + 1 >= axis.limit() {
                return Err("Leave a line after the group for its button");
            }
            let levels = pieces(&state.groups, first, last);
            if levels.iter().any(|p| p.2 >= MAX_LEVEL) {
                return Err("Groups can be seven deep");
            }
            for (a, b, level) in levels {
                state.groups.levels.set(a, b, Some(level + 1));
            }
        }
        OutlineChange::Ungroup { first, last } => {
            let levels = pieces(&state.groups, first, last);
            if levels.iter().all(|p| p.2 == 0) {
                return Err("These lines are in no group");
            }
            for &(a, _, level) in &levels {
                let folded = |level: u8| {
                    let g = state.groups.group_at(a, level)?;
                    state.is_folded(g).then_some(g)
                };
                // In a folded group around it the lines stay hidden.
                if let Some(g) = folded(level).filter(|_| folded(level - 1).is_none()) {
                    state.fold(g, false);
                }
            }
            for (a, b, level) in levels {
                let level = level.saturating_sub(1);
                state.groups.levels.set(a, b, (level > 0).then_some(level));
            }
            let folded = state.folded();
            state.mark(&folded);
        }
        OutlineChange::Fold(g, folded) => {
            if state.groups.group_at(g.first, g.level) != Some(g) {
                return Err("This group is gone");
            }
            state.fold(g, folded);
        }
        OutlineChange::Level(shown) => {
            let mut folded = Vec::new();
            for r in s.outline_axis(axis).levels.runs() {
                let hide = r.value >= shown;
                state.hidden.set(r.first, r.last, hide.then_some(()));
            }
            for list in state.groups.groups() {
                folded.extend(list.into_iter().filter(|g| g.level >= shown));
            }
            state.mark(&folded);
        }
        OutlineChange::After(after) => {
            let folded = state.folded();
            state.groups.after = after;
            state.mark(&folded);
        }
        OutlineChange::Clear => {
            for g in state.folded() {
                state.hidden.set(g.first, g.last, None);
            }
            let after = state.groups.after;
            state.groups = OutlineAxis {
                after,
                ..Outline::default().rows
            };
        }
    }
    if state.hidden.next_free(0) >= axis.limit() {
        return Err("At least one row and column must stay visible");
    }
    let mut ops = Vec::new();
    if state.groups != *s.outline_axis(axis) {
        let mut outline = s.outline.clone();
        match axis {
            Axis::Rows => outline.rows = state.groups,
            Axis::Cols => outline.cols = state.groups,
        }
        let part = SheetPart::Outline(Box::new(outline));
        ops.push(SheetOp::SetPart { sheet, part });
    }
    if state.hidden != *old_hidden {
        let part = match axis {
            Axis::Rows => SheetPart::HiddenRows(state.hidden),
            Axis::Cols => SheetPart::HiddenCols(state.hidden),
        };
        ops.push(SheetOp::SetPart { sheet, part });
    }
    Ok(ops)
}

/// `first..=last` cut where the level changes.
fn pieces(groups: &OutlineAxis, first: u32, last: u32) -> Vec<(u32, u32, u8)> {
    let mut out = Vec::new();
    let mut at = first;
    let runs = groups.levels.runs();
    for r in &runs[runs.partition_point(|r| r.last < first)..] {
        if r.first > last {
            break;
        }
        if r.first > at {
            out.push((at, r.first - 1, 0));
        }
        let (a, b) = (r.first.max(first), r.last.min(last));
        out.push((a, b, r.value));
        at = b + 1;
    }
    if at <= last {
        out.push((at, last, 0));
    }
    out
}
