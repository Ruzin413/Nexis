//! Merged cells, row heights, hidden rows and columns, and frozen panes.

use ed_model::sheet::{Cell, CellRef, Frozen, HAlign, SheetPart, Style, usable_merges};
use ed_model::sheet_ops::{Axis, SheetOp};

use crate::book::{Book, BookError, empty_cell, rewrite_formula, style_id};
use crate::nav::{Dir, Rect, has_content, step};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Merge {
    /// One cell with its text centered.
    Center,
    /// One cell for each row.
    Across,
    One,
}

impl Book {
    /// Merges the cells of `r`. As in Excel the first cell with content
    /// gives it to the merged cell and the others lose theirs. Returns how
    /// many lost it.
    pub fn merge(&mut self, sheet: usize, r: Rect, how: Merge) -> Result<usize, BookError> {
        let s = self
            .sheet(sheet)
            .ok_or(BookError::Refused("There is no such sheet"))?;
        let mut merges = s.merges.clone();
        merges.retain(|m| !r.intersects(&(*m).into()));
        let targets: Vec<Rect> = match how {
            Merge::Across => {
                // Whole columns are merged as far down as there are cells.
                let used = s.cells.last_key_value().map_or(r.top, |(p, _)| p.row);
                let bottom = match r.full_cols() {
                    true => used,
                    false => r.bottom,
                };
                let row = |i| Rect {
                    top: i,
                    bottom: i,
                    ..r
                };
                (r.top..=bottom).map(row).collect()
            }
            _ => vec![r],
        };
        merges.extend(
            targets
                .iter()
                .map(|t| (*t).into())
                .filter(|m: &ed_model::sheet::CellRange| !m.is_cell()),
        );
        // Content by target: which cell keeps it and which are emptied.
        let mut filled: Vec<(CellRef, Cell)> = self
            .cells_in(sheet, r)
            .filter(|(_, c)| has_content(c))
            .map(|(p, c)| (*p, c.clone()))
            .collect();
        let label = if how == Merge::Center {
            "Merge and center"
        } else {
            "Merge cells"
        };
        self.transact(label, |tx| {
            let mut lost = 0;
            let mut rest = filled.drain(..).peekable();
            for t in &targets {
                let master = t.top_left();
                let mut first = true;
                while let Some((at, cell)) = rest.next_if(|(p, _)| p.row <= t.bottom) {
                    if at != master {
                        let left = empty_cell(&tx.doc().wb, sheet, at, cell.style);
                        tx.apply(&SheetOp::SetCell {
                            sheet,
                            at,
                            cell: left,
                        })?;
                        if first {
                            tx.apply(&SheetOp::set_cell(sheet, master, cell))?;
                        }
                    }
                    lost += usize::from(!first);
                    first = false;
                }
                if how == Merge::Center {
                    let wb = &tx.doc().wb;
                    let id = wb.sheets[sheet].style_at(master);
                    let old = wb.styles.get(id.0 as usize).cloned().unwrap_or_default();
                    let style = Style {
                        h_align: HAlign::Center,
                        ..old
                    };
                    let style = style_id(tx, &style)?;
                    tx.apply(&SheetOp::SetStyle {
                        sheet,
                        at: master,
                        style,
                    })?;
                }
            }
            let part = SheetPart::Merges(usable_merges(merges));
            tx.apply(&SheetOp::SetPart { sheet, part })?;
            Ok(lost)
        })
    }

    /// Splits every merged cell that touches `r`.
    pub fn unmerge(&mut self, sheet: usize, r: Rect) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let mut merges = s.merges.clone();
        merges.retain(|m| !r.intersects(&(*m).into()));
        if merges.len() == s.merges.len() {
            return Ok(());
        }
        self.set_part("Unmerge cells", sheet, SheetPart::Merges(merges))
    }

    pub(crate) fn set_part(
        &mut self,
        label: &str,
        sheet: usize,
        part: SheetPart,
    ) -> Result<(), BookError> {
        Ok(self.apply(label, &[SheetOp::SetPart { sheet, part }])?)
    }

    /// `r` grown until it covers every merged cell it touches. Whole rows
    /// and columns stay as they are.
    pub fn with_merges(&self, sheet: usize, mut r: Rect) -> Rect {
        if r.full_rows() || r.full_cols() {
            return r;
        }
        loop {
            let grown = self.merges_in(sheet, r).fold(r, |r, m| r.union(&m));
            if grown == r {
                return r;
            }
            r = grown;
        }
    }

    /// Height in points for rows `first..=last`; `None` fits their content.
    pub fn set_row_height(
        &mut self,
        sheet: usize,
        first: u32,
        last: u32,
        height: Option<f64>,
    ) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let mut heights = s.row_heights.clone();
        heights.set(first, last, height);
        self.set_part("Row height", sheet, SheetPart::RowHeights(heights))
    }

    /// Width in characters for columns `first..=last`, as one undo step.
    pub fn set_col_widths(
        &mut self,
        sheet: usize,
        first: u32,
        last: u32,
        width: Option<f64>,
    ) -> Result<(), BookError> {
        let ops: Vec<SheetOp> = (first..=last)
            .map(|col| SheetOp::SetColWidth { sheet, col, width })
            .collect();
        Ok(self.apply("Column width", &ops)?)
    }

    /// Hides or shows rows or columns `first..=last`.
    pub fn set_hidden(
        &mut self,
        sheet: usize,
        axis: Axis,
        first: u32,
        last: u32,
        hide: bool,
    ) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let mut lines = match axis {
            Axis::Rows => s.hidden_rows.clone(),
            Axis::Cols => s.hidden_cols.clone(),
        };
        lines.set(first, last, hide.then_some(()));
        if lines.next_free(0) >= axis.limit() {
            return Err(BookError::Refused(
                "At least one row and column must stay visible",
            ));
        }
        let (label, part) = match (axis, hide) {
            (Axis::Rows, true) => ("Hide rows", SheetPart::HiddenRows(lines)),
            (Axis::Rows, false) => ("Unhide rows", SheetPart::HiddenRows(lines)),
            (Axis::Cols, true) => ("Hide columns", SheetPart::HiddenCols(lines)),
            (Axis::Cols, false) => ("Unhide columns", SheetPart::HiddenCols(lines)),
        };
        self.set_part(label, sheet, part)
    }

    /// Deletes rows `first..=last` but for the ones the filter leaves out.
    pub fn delete_shown_rows(
        &mut self,
        sheet: usize,
        first: u32,
        last: u32,
    ) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let filtered = crate::filter::active(s).next().is_some()
            || crate::table_criteria::list_in(self.workbook(), sheet).is_some();
        let mut bands = Vec::new();
        let mut row = first;
        while row <= last {
            let from = if filtered {
                s.hidden_rows.next_free(row)
            } else {
                row
            };
            let runs = s.hidden_rows.runs();
            let next = runs.get(runs.partition_point(|r| r.first <= from));
            let next = next.filter(|_| filtered);
            let to = next.map_or(last, |r| (r.first - 1).min(last));
            if from > last {
                break;
            }
            bands.push((from, to - from + 1));
            row = to + 1;
        }
        if bands.len() > 500 {
            return Err(BookError::Refused(
                "These rows are in too many separate places. Sort by the filtered column first, then delete them",
            ));
        }
        // From the bottom up, so the places above stay right.
        let ops: Vec<SheetOp> = bands
            .into_iter()
            .rev()
            .map(|(at, count)| {
                SheetOp::delete(sheet, Axis::Rows, at, count).rewriting(rewrite_formula)
            })
            .collect();
        Ok(self.apply("Delete rows", &ops)?)
    }

    /// Keeps the first rows and columns in view; zero for none.
    pub fn freeze(&mut self, sheet: usize, rows: u32, cols: u32) -> Result<(), BookError> {
        let label = if rows + cols > 0 {
            "Freeze panes"
        } else {
            "Unfreeze panes"
        };
        self.as_one(label, |book| {
            if rows + cols > 0 {
                book.set_screen(sheet, label, |s| s.split = None)?;
            }
            book.set_part(label, sheet, SheetPart::Frozen(Frozen { rows, cols }))
        })
    }

    /// The nearest visible cell to `at`, looking first in `dir`.
    pub fn visible(&self, sheet: usize, at: CellRef, dir: Dir) -> CellRef {
        let Some(s) = self.sheet(sheet) else {
            return at;
        };
        let find = |lines: &ed_model::sheet::Lines, i: u32, limit: u32, back: bool| {
            let next = Some(lines.next_free(i)).filter(|n| *n < limit);
            let prev = lines.prev_free(i);
            let found = if back { prev.or(next) } else { next.or(prev) };
            found.unwrap_or(i)
        };
        let row = find(&s.hidden_rows, at.row, Axis::Rows.limit(), dir == Dir::Up);
        let col = find(&s.hidden_cols, at.col, Axis::Cols.limit(), dir == Dir::Left);
        CellRef { row, col }
    }

    /// The cell `count` visible cells from `from`, passing merged cells
    /// whole. The result may lie inside a merged cell.
    pub fn step(&self, sheet: usize, from: CellRef, dir: Dir, count: u32) -> CellRef {
        let mut at = from;
        for _ in 0..count.min(200) {
            let edge = match (self.merge_at(sheet, at), dir) {
                (None, _) => at,
                (Some(m), Dir::Up) => CellRef { row: m.top, ..at },
                (Some(m), Dir::Down) => CellRef {
                    row: m.bottom,
                    ..at
                },
                (Some(m), Dir::Left) => CellRef { col: m.left, ..at },
                (Some(m), Dir::Right) => CellRef { col: m.right, ..at },
            };
            let next = self.visible(sheet, step(edge, dir, 1), dir);
            // At the edge of what shows, stay.
            let forward = match dir {
                Dir::Up => next.row < edge.row,
                Dir::Down => next.row > edge.row,
                Dir::Left => next.col < edge.col,
                Dir::Right => next.col > edge.col,
            };
            if !forward {
                return at;
            }
            at = next;
        }
        at
    }

    /// True when nothing but blanks is in `r`.
    pub fn is_blank(&self, sheet: usize, r: Rect) -> bool {
        !self.cells_in(sheet, r).any(|(_, c)| has_content(c))
            && self.arrays_in(sheet, r).next().is_none()
    }
}
