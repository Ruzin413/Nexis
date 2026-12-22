//! Groups of rows and columns that fold to one line.

use super::{Lines, Runs};
use crate::sheet_ops::Axis;

/// The most groups inside each other.
pub const MAX_LEVEL: u8 = 7;

#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    pub rows: OutlineAxis,
    pub cols: OutlineAxis,
}

impl Default for Outline {
    fn default() -> Self {
        let axis = OutlineAxis {
            levels: Runs::default(),
            folded: Lines::default(),
            after: true,
        };
        Outline {
            rows: axis.clone(),
            cols: axis,
        }
    }
}

impl Outline {
    /// Follows inserted and deleted lines. New ones between lines of a group
    /// belong to it.
    pub(crate) fn shift(&mut self, axis: Axis, at: u32, count: u32, insert: bool) {
        let limit = axis.limit();
        let o = match axis {
            Axis::Rows => &mut self.rows,
            Axis::Cols => &mut self.cols,
        };
        if o.is_empty() && o.folded.is_empty() {
            return;
        }
        if !insert {
            o.levels.delete_lines(at, count);
            o.folded.delete_lines(at, count);
            return;
        }
        let before = at.checked_sub(1).map_or(0, |l| o.level(l));
        let between = before.min(o.level(at));
        o.levels.insert_lines(at, count, limit);
        o.folded.insert_lines(at, count, limit);
        if between > 0 {
            o.levels.set(at, at + count - 1, Some(between));
        }
    }
}

/// The groups of the rows, or of the columns.
#[derive(Clone, Debug, PartialEq)]
pub struct OutlineAxis {
    /// In how many groups a line is; 1 to [`MAX_LEVEL`].
    pub levels: Runs<u8>,
    /// The lines beside a folded group, which bear its button.
    pub folded: Lines,
    /// The totals, and with them the buttons, stand below or right of their
    /// groups, not above or left of them.
    pub after: bool,
}

/// Lines that fold together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LineGroup {
    /// 1 for the outermost.
    pub level: u8,
    pub first: u32,
    pub last: u32,
}

impl OutlineAxis {
    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
    }

    pub fn level(&self, line: u32) -> u8 {
        self.levels.get(line).unwrap_or(0)
    }

    /// The deepest level there is.
    pub fn depth(&self) -> u8 {
        self.levels
            .runs()
            .iter()
            .map(|r| r.value)
            .max()
            .unwrap_or(0)
    }

    /// The line with the button of a group, unless the group begins with the
    /// first line and the button would stand before it.
    pub fn button(&self, g: LineGroup) -> Option<u32> {
        match self.after {
            true => Some(g.last + 1),
            false => g.first.checked_sub(1),
        }
    }

    /// All groups, those of each level in order.
    pub fn groups(&self) -> Vec<Vec<LineGroup>> {
        let mut all: Vec<Vec<LineGroup>> = vec![Vec::new(); self.depth().into()];
        for r in self.levels.runs() {
            for level in 1..=r.value {
                let list = &mut all[usize::from(level) - 1];
                match list.last_mut().filter(|g| g.last + 1 == r.first) {
                    Some(g) => g.last = r.last,
                    None => list.push(LineGroup {
                        level,
                        first: r.first,
                        last: r.last,
                    }),
                }
            }
        }
        all
    }

    /// The group of `level` that `line` is in.
    pub fn group_at(&self, line: u32, level: u8) -> Option<LineGroup> {
        let runs = self.levels.runs();
        let i = runs.partition_point(|r| r.last < line);
        let deep = |i: usize| runs.get(i).is_some_and(|r| r.value >= level);
        if level == 0 || !deep(i) || runs[i].first > line {
            return None;
        }
        let (mut a, mut b) = (i, i);
        while a > 0 && deep(a - 1) && runs[a - 1].last + 1 == runs[a].first {
            a -= 1;
        }
        while deep(b + 1) && runs[b].last + 1 == runs[b + 1].first {
            b += 1;
        }
        Some(LineGroup {
            level,
            first: runs[a].first,
            last: runs[b].last,
        })
    }

    pub(crate) fn is_valid(&self, limit: u32) -> bool {
        self.levels.is_valid(limit)
            && self.folded.is_valid(limit)
            && self
                .levels
                .runs()
                .iter()
                .all(|r| (1..=MAX_LEVEL).contains(&r.value))
    }
}
