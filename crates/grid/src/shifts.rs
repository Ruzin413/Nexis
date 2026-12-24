//! Where the rows and columns of a sheet stand once others were put in or
//! taken out, and back.

use ed_model::sheet::CellRef;
use ed_model::sheet_ops::Axis;

use crate::nav::Rect;

#[derive(Clone, Debug, PartialEq)]
enum Step {
    In {
        axis: Axis,
        at: u32,
        count: u32,
    },
    Out {
        axis: Axis,
        at: u32,
        count: u32,
    },
    /// Lines that were taken out show again from `at` on, by their numbers
    /// before all steps.
    Back {
        axis: Axis,
        at: u32,
        lines: Vec<u32>,
    },
}

/// Rows and columns that were put into a sheet and taken out, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shifts(Vec<Step>);

fn part(axis: Axis, at: CellRef) -> u32 {
    match axis {
        Axis::Rows => at.row,
        Axis::Cols => at.col,
    }
}

fn ends(axis: Axis, r: Rect) -> (u32, u32) {
    match axis {
        Axis::Rows => (r.top, r.bottom),
        Axis::Cols => (r.left, r.right),
    }
}

fn with_ends(axis: Axis, r: Rect, (first, last): (u32, u32)) -> Rect {
    match axis {
        Axis::Rows => Rect {
            top: first,
            bottom: last,
            ..r
        },
        Axis::Cols => Rect {
            left: first,
            right: last,
            ..r
        },
    }
}

/// A place in the sheet after `count` lines came at `at`: what was there
/// goes on behind them.
pub fn pushed(axis: Axis, at: u32, count: u32, r: Rect) -> Rect {
    let to = |line: u32| match line >= at {
        true => line.saturating_add(count),
        false => line,
    };
    let (first, last) = ends(axis, r);
    with_ends(axis, r, (to(first), to(last)))
}

/// The same after `count` lines at `at` went; what was in them alone is
/// where they were.
pub fn pulled(axis: Axis, at: u32, count: u32, r: Rect) -> Rect {
    let end = at.saturating_add(count);
    let (first, last) = ends(axis, r);
    let first = match first {
        l if l >= end => l - count,
        l => l.min(at),
    };
    let last = match last {
        l if l >= end => l - count,
        l if l >= at => at.saturating_sub(1).max(first),
        l => l,
    };
    with_ends(axis, r, (first, last))
}

impl Shifts {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn put_in(&mut self, axis: Axis, at: u32, count: u32) {
        self.0.push(Step::In { axis, at, count });
    }

    pub fn take_out(&mut self, axis: Axis, at: u32, count: u32) {
        self.0.push(Step::Out { axis, at, count });
    }

    pub fn show_again(&mut self, axis: Axis, at: u32, lines: Vec<u32>) {
        self.0.push(Step::Back { axis, at, lines });
    }

    /// Where a line is now; `None` when it was taken out.
    pub fn now(&self, axis: Axis, line: u32) -> Option<u32> {
        let mut now = Some(line);
        for step in &self.0 {
            now = match step {
                Step::In { axis: a, at, count } if *a == axis => {
                    now.map(|n| if n >= *at { n + count } else { n })
                }
                Step::Out { axis: a, at, count } if *a == axis => match now {
                    Some(n) if n >= at + count => Some(n - count),
                    Some(n) if n >= *at => None,
                    n => n,
                },
                Step::Back { axis: a, at, lines } if *a == axis => {
                    let again = lines.iter().position(|l| *l == line);
                    let len = lines.len() as u32;
                    match again {
                        Some(i) => Some(at + i as u32),
                        None => now.map(|n| if n >= *at { n + len } else { n }),
                    }
                }
                _ => now,
            };
        }
        now
    }

    /// What a line was before all steps, `None` for a new one, and whether
    /// it only shows again.
    pub fn before(&self, axis: Axis, line: u32) -> (Option<u32>, bool) {
        let mut was = line;
        for step in self.0.iter().rev() {
            match step {
                Step::In { axis: a, at, count } if *a == axis && was >= *at => {
                    if was < at + count {
                        return (None, false);
                    }
                    was -= count;
                }
                Step::Out { axis: a, at, count } if *a == axis && was >= *at => was += count,
                Step::Back { axis: a, at, lines } if *a == axis && was >= *at => {
                    match lines.get((was - at) as usize) {
                        Some(line) => return (Some(*line), true),
                        None => was -= lines.len() as u32,
                    }
                }
                _ => {}
            }
        }
        (Some(was), false)
    }

    /// Where a line is now, or the first of those after it that is there.
    pub fn near(&self, axis: Axis, line: u32) -> u32 {
        let after = (line..=line.saturating_add(1000)).find_map(|l| self.now(axis, l));
        after.unwrap_or(line)
    }

    /// The line before all steps that is or follows this one.
    pub fn near_before(&self, axis: Axis, line: u32) -> u32 {
        let after = (line..=line.saturating_add(1000)).find_map(|l| self.before(axis, l).0);
        after.unwrap_or(line)
    }

    pub fn cell_now(&self, at: CellRef) -> CellRef {
        CellRef {
            row: self.near(Axis::Rows, at.row),
            col: self.near(Axis::Cols, at.col),
        }
    }

    /// The cell before all steps, `None` for one in a new line.
    pub fn cell_before(&self, at: CellRef) -> Option<CellRef> {
        Some(CellRef {
            row: self.before(Axis::Rows, at.row).0?,
            col: self.before(Axis::Cols, at.col).0?,
        })
    }

    /// Whether a cell is in a line that was taken out.
    pub fn is_gone(&self, at: CellRef) -> bool {
        [Axis::Rows, Axis::Cols]
            .into_iter()
            .any(|a| self.before(a, part(a, at)).1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Axis = Axis::Rows;

    #[test]
    fn lines_are_found_in_both_directions() {
        let mut s = Shifts::default();
        // Rows 0..10: two new ones at 3, then the old rows 5 and 6 go.
        s.put_in(R, 3, 2);
        s.take_out(R, 7, 2);
        let now: Vec<Option<u32>> = (0..10).map(|l| s.now(R, l)).collect();
        let all = [0, 1, 2, 5, 6].map(Some);
        assert_eq!(now[..5], all);
        assert_eq!(now[5..], [None, None, Some(7), Some(8), Some(9)]);
        let before: Vec<Option<u32>> = (0..10).map(|l| s.before(R, l).0).collect();
        let old = [0, 1, 2].map(Some).to_vec();
        let rest = [None, None, Some(3), Some(4), Some(7), Some(8), Some(9)];
        assert_eq!(before, [old, rest.to_vec()].concat());
        // Those that went show again in their place.
        s.show_again(R, 7, vec![5, 6]);
        assert_eq!(
            (s.now(R, 5), s.now(R, 6), s.now(R, 7)),
            (Some(7), Some(8), Some(9))
        );
        assert_eq!(s.before(R, 8), (Some(6), true));
        assert_eq!(s.before(R, 9), (Some(7), false));
        for l in 0..40 {
            assert_eq!(s.before(R, s.now(R, l).unwrap()).0, Some(l));
        }
        // The columns know nothing of it.
        assert_eq!(s.now(Axis::Cols, 5), Some(5));
        assert_eq!(s.near_before(R, 3), 3);
        assert!(s.is_gone(CellRef { row: 7, col: 0 }));
    }

    #[test]
    fn places_go_along() {
        let r = |top, bottom| Rect {
            top,
            bottom,
            left: 1,
            right: 2,
        };
        assert_eq!(pushed(R, 3, 1, r(3, 4)), r(4, 5));
        assert_eq!(pushed(R, 3, 1, r(2, 3)), r(2, 4));
        assert_eq!(pulled(R, 3, 2, r(6, 7)), r(4, 5));
        assert_eq!(pulled(R, 3, 2, r(1, 3)), r(1, 2));
        assert_eq!(pulled(R, 3, 2, r(3, 4)), r(3, 3));
        assert_eq!(pulled(R, 0, 2, r(0, 0)), r(0, 0));
        assert_eq!(pushed(Axis::Cols, 0, 1, r(1, 1)).left, 2);
    }
}
