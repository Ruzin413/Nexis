//! Where the cells that proposals change stand once all of them are done:
//! rows, columns and sheets that come and go move what is behind them.

use std::collections::HashSet;

use ed_grid::nav::Rect;
use ed_grid::{GoneLines, ProposedCells, Shifts, pulled, pushed};
use ed_model::sheet::{Anchor, CellRef, SheetPart, Workbook};
use ed_model::sheet_ops::{Axis, MAX_COLS, MAX_ROWS, SheetOp, SheetTarget};
use ed_model::suggest::Proposed;

/// More rows or columns that go are not shown in their place.
const MOST_GONE: u32 = 2_000;

#[derive(Default)]
pub(super) struct Places {
    pub cards: Vec<ProposedCells>,
    pub moved: Vec<(usize, Shifts)>,
    pub written: HashSet<(usize, CellRef)>,
    pub gone: Vec<GoneLines>,
}

fn lines_of(axis: Axis, at: u32, count: u32) -> Rect {
    let last = at.saturating_add(count.max(1) - 1);
    match axis {
        Axis::Rows => Rect {
            top: at,
            bottom: last.min(MAX_ROWS - 1),
            left: 0,
            right: MAX_COLS - 1,
        },
        Axis::Cols => Rect {
            top: 0,
            bottom: MAX_ROWS - 1,
            left: at,
            right: last.min(MAX_COLS - 1),
        },
    }
}

/// Adds a place to those of a card, one area for each sheet.
fn grow(places: &mut Vec<(usize, Rect)>, sheet: usize, r: Rect) {
    match places.iter_mut().find(|p| p.0 == sheet) {
        Some((_, all)) => *all = all.union(&r),
        None => places.push((sheet, r)),
    }
}

impl Places {
    /// A card whose operations are done now, after all before it.
    pub fn follow(&mut self, card: u64, title: String, ops: &[Proposed<Workbook>]) {
        self.cards.push(ProposedCells {
            card,
            title,
            places: Vec::new(),
        });
        for p in ops {
            self.step(card, &p.op);
            let Some(now) = self.cards.last_mut() else {
                return;
            };
            for c in p.changes.iter().filter(|c| c.old != c.new) {
                match &c.target {
                    SheetTarget::Cell { sheet, at } => {
                        grow(&mut now.places, *sheet, Rect::cell(*at));
                        self.written.insert((*sheet, *at));
                    }
                    SheetTarget::Range { sheet, range } => {
                        grow(&mut now.places, *sheet, Rect::from(*range));
                    }
                    _ => {}
                }
            }
        }
    }

    /// Moves what is known already, and notes what the operation is about.
    fn step(&mut self, card: u64, op: &SheetOp) {
        let corner = Rect::cell(CellRef { row: 0, col: 0 });
        let place = match op {
            SheetOp::Batch(all) => return all.iter().for_each(|op| self.step(card, op)),
            SheetOp::Insert {
                sheet,
                axis,
                at,
                count,
                ..
            } => {
                self.push(*sheet, *axis, *at, *count);
                (*sheet, lines_of(*axis, *at, *count))
            }
            SheetOp::Delete {
                sheet,
                axis,
                at,
                count,
                ..
            } => {
                self.pull(card, *sheet, *axis, *at, *count);
                // Where they were.
                (*sheet, lines_of(*axis, *at, 1))
            }
            SheetOp::AddSheet { index, .. } => {
                self.renumber(|s| Some(s + usize::from(s >= *index)));
                (*index, corner)
            }
            SheetOp::RemoveSheet { index, .. } => {
                return self.renumber(|s| (s != *index).then(|| s - usize::from(s > *index)));
            }
            SheetOp::MoveSheet { from, to } => {
                let (from, to) = (*from, *to);
                return self.renumber(|s| {
                    Some(match s {
                        s if s == from => to,
                        s if from < s && s <= to => s - 1,
                        s if to <= s && s < from => s + 1,
                        s => s,
                    })
                });
            }
            SheetOp::SetPart {
                sheet,
                part: SheetPart::Drawings(all),
            } => {
                // The last one is the new one.
                let from = all.last().and_then(|d| match &d.anchor {
                    Anchor::Cells { from, .. } | Anchor::Cell { from, .. } => Some(from.cell),
                    Anchor::Sheet { .. } => None,
                });
                (*sheet, from.map_or(corner, Rect::cell))
            }
            // The last one is the new one.
            SheetOp::ChangeTables { sheet, tables, .. } => {
                let r = tables.last().map(|t| Rect::from(t.range));
                (*sheet, r.unwrap_or(corner))
            }
            _ => return,
        };
        if let Some(now) = self.cards.last_mut() {
            grow(&mut now.places, place.0, place.1);
        }
    }

    /// Gives every sheet another number; `None` when it is gone.
    fn renumber(&mut self, to: impl Fn(usize) -> Option<usize>) {
        for c in &mut self.cards {
            c.places.retain_mut(|p| to(p.0).map(|n| p.0 = n).is_some());
        }
        self.moved
            .retain_mut(|m| to(m.0).map(|n| m.0 = n).is_some());
        self.gone
            .retain_mut(|g| to(g.sheet).map(|n| g.sheet = n).is_some());
        let written = std::mem::take(&mut self.written).into_iter();
        self.written = written.filter_map(|(s, at)| Some((to(s)?, at))).collect();
    }

    fn shifts(&mut self, sheet: usize) -> &mut Shifts {
        let at = match self.moved.iter().position(|m| m.0 == sheet) {
            Some(at) => at,
            None => {
                self.moved.push((sheet, Shifts::default()));
                self.moved.len() - 1
            }
        };
        &mut self.moved[at].1
    }

    fn move_cells(&mut self, sheet: usize, to: impl Fn(Rect) -> Rect) {
        let places = self.cards.iter_mut().flat_map(|c| &mut c.places);
        for p in places.filter(|p| p.0 == sheet) {
            p.1 = to(p.1);
        }
        let written = std::mem::take(&mut self.written).into_iter();
        let moved = written.map(|(s, at)| match s == sheet {
            true => (s, to(Rect::cell(at)).top_left()),
            false => (s, at),
        });
        self.written = moved.collect();
    }

    fn push(&mut self, sheet: usize, axis: Axis, at: u32, count: u32) {
        self.move_cells(sheet, |r| pushed(axis, at, count, r));
        for g in &mut self.gone {
            if (g.sheet, g.axis) == (sheet, axis) && g.at >= at {
                g.at += count;
            }
        }
        self.shifts(sheet).put_in(axis, at, count);
    }

    fn pull(&mut self, card: u64, sheet: usize, axis: Axis, at: u32, count: u32) {
        let end = at.saturating_add(count);
        self.written.retain(|(s, cell)| {
            let line = match axis {
                Axis::Rows => cell.row,
                Axis::Cols => cell.col,
            };
            *s != sheet || !(at..end).contains(&line)
        });
        self.move_cells(sheet, |r| pulled(axis, at, count, r));
        for g in &mut self.gone {
            if (g.sheet, g.axis) == (sheet, axis) && g.at > at {
                g.at = g.at.max(end) - count;
            }
        }
        let shifts = self.shifts(sheet);
        let lines: Vec<u32> = match count <= MOST_GONE {
            true => (at..end).filter_map(|l| shifts.before(axis, l).0).collect(),
            false => Vec::new(),
        };
        shifts.take_out(axis, at, count);
        if !lines.is_empty() {
            self.gone.push(GoneLines {
                card,
                sheet,
                axis,
                at,
                lines,
            });
        }
    }
}
