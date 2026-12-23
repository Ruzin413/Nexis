//! Where undo and redo changed something, so that the user sees it happen.

use ed_model::sheet::CellRef;
use ed_model::sheet_ops::{Axis, SheetOp};
use gpui::Context;

use crate::nav::Rect;
use crate::view::SheetView;

/// The cells changed in one sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    sheet: usize,
    /// `None`: something else than cells.
    area: Option<Rect>,
    first: CellRef,
    /// How many cells, some perhaps counted twice.
    cells: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Changed {
    places: Vec<Place>,
    /// Sheets came, went or moved, which their tabs show.
    tabs: bool,
}

fn size(r: &Rect) -> u64 {
    u64::from(r.rows()) * u64::from(r.cols())
}

fn band(axis: Axis, at: u32, count: u32) -> Rect {
    let all = Rect::whole_sheet();
    let last = at.saturating_add(count.saturating_sub(1));
    match axis {
        Axis::Rows => Rect {
            top: at,
            bottom: last.min(all.bottom),
            ..all
        },
        Axis::Cols => Rect {
            left: at,
            right: last.min(all.right),
            ..all
        },
    }
}

impl Changed {
    pub(crate) fn note(&mut self, op: &SheetOp) {
        match *op {
            SheetOp::Batch(ref ops) => ops.iter().for_each(|op| self.note(op)),
            SheetOp::SetCell { sheet, at, .. } | SheetOp::SetStyle { sheet, at, .. } => {
                self.add(sheet, Some(Rect::cell(at)));
            }
            SheetOp::SetBandStyle {
                sheet, axis, index, ..
            } => self.add(sheet, Some(band(axis, index, 1))),
            SheetOp::Insert {
                sheet,
                axis,
                at,
                count,
                ..
            }
            | SheetOp::Delete {
                sheet,
                axis,
                at,
                count,
                ..
            } => self.add(sheet, Some(band(axis, at, count))),
            SheetOp::Reorder { sheet, range, .. } => self.add(sheet, Some(range.into())),
            SheetOp::SetColWidth { sheet, .. }
            | SheetOp::SetPart { sheet, .. }
            | SheetOp::ChangeTables { sheet, .. } => self.add(sheet, None),
            SheetOp::AddSheet { .. }
            | SheetOp::RemoveSheet { .. }
            | SheetOp::RenameSheet { .. }
            | SheetOp::MoveSheet { .. } => self.tabs = true,
            SheetOp::AddStyle(_)
            | SheetOp::RemoveLastStyle
            | SheetOp::SetNames(_)
            | SheetOp::SetDesign(_)
            | SheetOp::SetBookProtection(_) => {}
        }
    }

    fn add(&mut self, sheet: usize, area: Option<Rect>) {
        let here = self.places.iter().rposition(|p| p.sheet == sheet);
        let here = here.unwrap_or_else(|| {
            self.places.push(Place {
                sheet,
                area: None,
                first: CellRef::default(),
                cells: 0,
            });
            self.places.len() - 1
        });
        let Some(area) = area else { return };
        let place = &mut self.places[here];
        let at = area.top_left();
        let before = (at.row, at.col) < (place.first.row, place.first.col);
        if place.area.is_none() || before {
            place.first = at;
        }
        place.cells += size(&area);
        place.area = Some(place.area.map_or(area, |a| a.union(&area)));
    }

    /// The sheet to show and what to select in it, for somebody who sees
    /// `sheet` and has `selected` there.
    fn show(&self, sheet: usize, selected: &[Rect]) -> Option<(usize, Option<Rect>)> {
        if self.tabs {
            return None;
        }
        let here = self.places.iter().find(|p| p.sheet == sheet);
        let place = here.or(self.places.first())?;
        let Some(area) = place.area else {
            return Some((place.sheet, None));
        };
        let whole = place.cells >= size(&area);
        let seen = here.is_some()
            && selected.iter().any(|r| match whole {
                true => r.union(&area) == *r,
                false => r.intersects(&area),
            });
        let to = match whole {
            true => area,
            false => Rect::cell(place.first),
        };
        Some((place.sheet, (!seen).then_some(to)))
    }
}

impl SheetView {
    /// Goes to what undo or redo changed.
    pub(crate) fn show_change(&mut self, cx: &mut Context<Self>) {
        let Some(changed) = self.book.take_changed() else {
            return;
        };
        let Some((sheet, area)) = changed.show(self.sheet, &self.rects()) else {
            return;
        };
        if sheet >= self.book.sheet_count() || !self.book.tab(sheet).is_shown() {
            return;
        }
        match area {
            Some(area) => self.go_to(sheet, area, cx),
            None => self.set_sheet(sheet, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(sheet: usize, row: u32, col: u32) -> SheetOp {
        SheetOp::clear_cell(sheet, CellRef { row, col })
    }

    fn rect(top: u32, left: u32, bottom: u32, right: u32) -> Rect {
        Rect {
            top,
            left,
            bottom,
            right,
        }
    }

    fn changed(ops: Vec<SheetOp>) -> Changed {
        let mut c = Changed::default();
        c.note(&SheetOp::Batch(ops));
        c
    }

    #[test]
    fn undo_goes_to_what_it_changed() {
        let far = rect(9, 9, 9, 9);
        let block = changed(vec![
            cell(1, 1, 1),
            cell(1, 0, 1),
            cell(1, 0, 0),
            cell(1, 1, 0),
        ]);
        let all = rect(0, 0, 1, 1);
        assert_eq!(block.show(1, &[far]), Some((1, Some(all))));
        assert_eq!(block.show(0, &[all]), Some((1, Some(all))));
        // It is selected already, with more cells.
        assert_eq!(block.show(1, &[rect(0, 0, 9, 1)]), Some((1, None)));

        // Cells here and there: the first one, unless one is selected.
        let some = changed(vec![cell(0, 7, 3), cell(0, 2, 5)]);
        let first = rect(2, 5, 2, 5);
        assert_eq!(some.show(0, &[far]), Some((0, Some(first))));
        assert_eq!(some.show(0, &[far, rect(0, 0, 3, 3)]), Some((0, None)));

        // The sheet the user sees, when it changed too.
        let both = changed(vec![cell(0, 0, 0), cell(2, 4, 4)]);
        let there = rect(4, 4, 4, 4);
        assert_eq!(both.show(2, &[far]), Some((2, Some(there))));

        let rows = changed(vec![SheetOp::delete(0, Axis::Rows, 3, 2)]);
        let band = rows.show(0, &[far]).unwrap().1.unwrap();
        assert_eq!((band.top, band.bottom), (3, 4));
        assert!(band.full_rows());

        assert_eq!(changed(vec![SheetOp::remove_sheet(0)]).show(0, &[]), None);
        assert_eq!(changed(Vec::new()).show(0, &[]), None);
    }
}
