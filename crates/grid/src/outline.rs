//! Groups of rows and columns in the book.

use ed_model::sheet::Outline;
use ed_model::sheet_ops::{Axis, OutlineChange, change_outline};

use crate::book::{Book, BookError};

impl Book {
    pub fn outline(&self, sheet: usize) -> Option<&Outline> {
        self.sheet(sheet).map(|s| &s.outline)
    }

    /// Changes the groups of rows or columns, as one undo step.
    pub fn change_outline(
        &mut self,
        sheet: usize,
        axis: Axis,
        change: OutlineChange,
    ) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let ops = change_outline(s, sheet, axis, change).map_err(BookError::Refused)?;
        if ops.is_empty() {
            return Ok(());
        }
        let label = match change {
            OutlineChange::Group { .. } => "Group",
            OutlineChange::Ungroup { .. } => "Ungroup",
            OutlineChange::Fold(_, true) => "Fold group",
            OutlineChange::Fold(_, false) => "Open group",
            OutlineChange::Level(_) => "Show level",
            OutlineChange::After(_) => "Place of totals",
            OutlineChange::Clear => "Clear groups",
        };
        Ok(self.apply(label, &ops)?)
    }

    /// Takes away the groups of rows and of columns.
    pub fn clear_outline(&mut self, sheet: usize) -> Result<(), BookError> {
        self.transact("Clear groups", |tx| {
            let mut any = false;
            for axis in [Axis::Rows, Axis::Cols] {
                let Some(s) = tx.doc().wb.sheets.get(sheet) else {
                    return Ok(());
                };
                let ops = change_outline(s, sheet, axis, OutlineChange::Clear);
                for op in ops.map_err(BookError::Refused)? {
                    tx.apply(&op)?;
                    any = true;
                }
            }
            match any {
                true => Ok(()),
                false => Err(BookError::Refused("This sheet has no groups")),
            }
        })
    }
}
