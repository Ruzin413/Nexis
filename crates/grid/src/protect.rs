//! What a protected sheet or workbook refuses.

use ed_model::sheet::{
    BookProtection, Cell, CellRange, CellRef, Password, Permission, Sheet, SheetPart,
    SheetProtection, Workbook,
};
use ed_model::sheet_ops::{Axis, SheetError, SheetOp};

use crate::book::{Book, BookError};
use crate::nav::Rect;

const CELL: &str = "This cell is protected. To change it, choose Review > Unprotect Sheet first.";
const SHEET: &str =
    "The sheet is protected against this. To do it, choose Review > Unprotect Sheet first.";
const BOOK: &str = "The workbook is protected: its sheets stay as they are. To change them, choose Review > Unprotect Workbook first.";

/// The passwords of ranges that were answered in this session.
#[derive(Debug, Default)]
pub(crate) struct Opened(Vec<Password>);

impl Opened {
    /// Whether `sheet` lets the cell at `at` be changed.
    pub fn lets(&self, wb: &Workbook, sheet: &Sheet, at: CellRef) -> bool {
        let p = &sheet.protection;
        !p.on || is_unlocked(wb, sheet, at) || self.in_range(p, at)
    }

    fn in_range(&self, p: &SheetProtection, at: CellRef) -> bool {
        p.edit_ranges.iter().any(|r| {
            r.ranges.iter().any(|r| r.contains(at))
                && r.password.as_ref().is_none_or(|p| self.0.contains(p))
        })
    }

    /// Whether every cell of a range can be changed. Cells that are not
    /// there count by the format of their row or column.
    fn lets_all(&self, wb: &Workbook, sheet: &Sheet, r: &CellRange) -> bool {
        let p = &sheet.protection;
        let open = p.edit_ranges.iter().any(|e| {
            e.password.as_ref().is_none_or(|p| self.0.contains(p))
                && e.ranges.iter().any(|a| {
                    a.top <= r.top && a.bottom >= r.bottom && a.left <= r.left && a.right >= r.right
                })
        });
        if !p.on || open {
            return true;
        }
        let rows = CellRef { row: r.top, col: 0 }..CellRef {
            row: r.bottom + 1,
            col: 0,
        };
        let cells = sheet.cells.range(rows).filter(|(at, _)| r.contains(**at));
        let mut count = 0u64;
        for (at, _) in cells {
            if !self.lets(wb, sheet, *at) {
                return false;
            }
            count += 1;
        }
        let area = u64::from(r.bottom - r.top + 1) * u64::from(r.right - r.left + 1);
        if count == area {
            return true;
        }
        let free = |style: Option<&ed_model::sheet::StyleId>| {
            style.is_some_and(|s| wb.styles.get(s.0 as usize).is_some_and(|s| s.unlocked))
        };
        (r.left..=r.right).all(|c| free(sheet.col_styles.get(&c)))
            || r.bottom - r.top < 10_000
                && (r.top..=r.bottom).all(|row| free(sheet.row_styles.get(&row)))
            || area <= 10_000
                && (r.top..=r.bottom).all(|row| {
                    (r.left..=r.right).all(|col| self.lets(wb, sheet, CellRef { row, col }))
                })
    }
}

pub(crate) fn is_unlocked(wb: &Workbook, sheet: &Sheet, at: CellRef) -> bool {
    let style = sheet.style_at(at);
    wb.styles.get(style.0 as usize).is_some_and(|s| s.unlocked)
}

/// Refuses what the protection of `wb` does not let through.
pub(crate) fn check(wb: &Workbook, opened: &Opened, op: &SheetOp) -> Result<(), SheetError> {
    let refuse = |why| Err(SheetError::Protected(why));
    // Almost always nothing is protected.
    if !wb.protection.structure && wb.sheets.iter().all(|s| !s.protection.on) {
        return Ok(());
    }
    let lets = |sheet: usize, what: Permission| {
        let sheet = wb.sheets.get(sheet);
        match sheet.is_none_or(|s| s.protection.lets(what)) {
            true => Ok(()),
            false => refuse(SHEET),
        }
    };
    let on = |sheet: usize| wb.sheets.get(sheet).filter(|s| s.protection.on);
    let locks = |style: ed_model::sheet::StyleId| {
        let style = wb.styles.get(style.0 as usize);
        style.map(|s| (s.unlocked, s.formula_hidden))
    };
    match op {
        SheetOp::Batch(ops) => ops.iter().try_for_each(|op| check(wb, opened, op)),
        SheetOp::SetCell { sheet, at, cell } => {
            let Some(s) = on(*sheet) else { return Ok(()) };
            let old = s.cells.get(at);
            let blank = Cell::default();
            let (was, now) = (old.unwrap_or(&blank), cell.as_ref().unwrap_or(&blank));
            let same = was.value == now.value && was.formula == now.formula;
            if !same && !opened.lets(wb, s, *at) {
                return refuse(CELL);
            }
            let style = cell.as_ref().map_or_else(|| s.band_style(*at), |c| c.style);
            if style == s.style_at(*at) {
                return Ok(());
            }
            // The style the list of styles gets in the same step is not
            // known yet, so nobody unlocks a cell with it.
            match locks(style) == locks(s.style_at(*at)) {
                true => lets(*sheet, Permission::FormatCells),
                false => refuse(SHEET),
            }
        }
        SheetOp::SetStyle { sheet, at, style } => {
            let Some(s) = on(*sheet) else { return Ok(()) };
            match locks(*style) == locks(s.style_at(*at)) {
                true => lets(*sheet, Permission::FormatCells),
                false => refuse(SHEET),
            }
        }
        SheetOp::SetBandStyle { sheet, .. } => match on(*sheet) {
            Some(_) => refuse(SHEET),
            None => Ok(()),
        },
        SheetOp::SetColWidth { sheet, .. } => lets(*sheet, Permission::FormatColumns),
        SheetOp::Insert { sheet, axis, .. } => match axis {
            Axis::Rows => lets(*sheet, Permission::InsertRows),
            Axis::Cols => lets(*sheet, Permission::InsertColumns),
        },
        SheetOp::Delete {
            sheet,
            axis,
            at,
            count,
            ..
        } => {
            let Some(s) = on(*sheet) else { return Ok(()) };
            lets(
                *sheet,
                match axis {
                    Axis::Rows => Permission::DeleteRows,
                    Axis::Cols => Permission::DeleteColumns,
                },
            )?;
            let within = |p: &CellRef| match axis {
                Axis::Rows => p.row >= *at && p.row - at < *count,
                Axis::Cols => p.col >= *at && p.col - at < *count,
            };
            let locked = |p: &CellRef| within(p) && !opened.lets(wb, s, *p);
            match s.cells.keys().any(locked) {
                true => refuse(CELL),
                false => Ok(()),
            }
        }
        SheetOp::Reorder { sheet, range, .. } => {
            let Some(s) = on(*sheet) else { return Ok(()) };
            lets(*sheet, Permission::Sort)?;
            match opened.lets_all(wb, s, range) {
                true => Ok(()),
                false => refuse(CELL),
            }
        }
        SheetOp::ChangeTables { sheet, .. } => match on(*sheet) {
            Some(_) => refuse(SHEET),
            None => Ok(()),
        },
        SheetOp::SetPart { sheet, part } => {
            if let SheetPart::Tab(tab) = part
                && wb.protection.structure
                && wb
                    .sheets
                    .get(*sheet)
                    .is_some_and(|s| s.tab.state != tab.state)
            {
                return refuse(BOOK);
            }
            let Some(s) = on(*sheet) else { return Ok(()) };
            let deletes = s.protection.permits(Permission::DeleteRows)
                || s.protection.permits(Permission::DeleteColumns);
            match part {
                SheetPart::Frozen(_)
                | SheetPart::PageSetup(_)
                | SheetPart::Screen(_)
                | SheetPart::Tab(_)
                | SheetPart::Protection(_) => Ok(()),
                // New rows are as high as the one before them.
                SheetPart::RowHeights(_) if s.protection.permits(Permission::InsertRows) => Ok(()),
                SheetPart::RowHeights(_) => lets(*sheet, Permission::FormatRows),
                SheetPart::HiddenRows(_) if s.protection.permits(Permission::Filter) => Ok(()),
                SheetPart::HiddenRows(_) => lets(*sheet, Permission::FormatRows),
                SheetPart::HiddenCols(_) => lets(*sheet, Permission::FormatColumns),
                // Written anew when their first rows or columns go.
                SheetPart::Rules(_) | SheetPart::Validations(_) if deletes => Ok(()),
                SheetPart::Rules(_) => lets(*sheet, Permission::FormatCells),
                SheetPart::Drawings(_) | SheetPart::Comments(_) => {
                    lets(*sheet, Permission::Objects)
                }
                SheetPart::Pivots(_) => lets(*sheet, Permission::Pivots),
                SheetPart::Links(_) => lets(*sheet, Permission::InsertLinks),
                SheetPart::Scenarios(_) => lets(*sheet, Permission::Scenarios),
                // The filter that is there can be used, not another one.
                SheetPart::Filter(new) => {
                    let area =
                        |f: &Option<Box<ed_model::sheet::Filter>>| f.as_ref().map(|f| f.range);
                    match area(new) == area(&s.filter) {
                        true => lets(*sheet, Permission::Filter),
                        false => refuse(SHEET),
                    }
                }
                SheetPart::Merges(_)
                | SheetPart::Validations(_)
                | SheetPart::Tables(_)
                | SheetPart::Sparks(_)
                | SheetPart::Outline(_) => refuse(SHEET),
            }
        }
        SheetOp::AddSheet { .. }
        | SheetOp::RemoveSheet { .. }
        | SheetOp::RenameSheet { .. }
        | SheetOp::MoveSheet { .. } => match wb.protection.structure {
            true => refuse(BOOK),
            false => Ok(()),
        },
        SheetOp::AddStyle(_)
        | SheetOp::RemoveLastStyle
        | SheetOp::SetNames(_)
        | SheetOp::SetDesign(_)
        | SheetOp::SetBookProtection(_) => Ok(()),
    }
}

/// What a cell that cannot be changed asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Locked {
    /// Nothing helps but ending the protection.
    Whole,
    /// The password of a range.
    Range,
}

impl Book {
    /// Protects a sheet, or ends it: `false` if `password` is not the one.
    pub fn protect_sheet(&mut self, sheet: usize, new: SheetProtection) -> Result<(), BookError> {
        let label = match (self.sheet(sheet).is_some_and(|s| s.protection.on), new.on) {
            (false, true) => "Protect sheet",
            (true, false) => "Unprotect sheet",
            _ => "Allow edit ranges",
        };
        let part = SheetPart::Protection(Box::new(new));
        Ok(self.apply(label, &[SheetOp::SetPart { sheet, part }])?)
    }

    pub fn unprotect_sheet(&mut self, sheet: usize, password: &str) -> Result<bool, BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(false);
        };
        if !s.protection.opens(password) {
            return Ok(false);
        }
        let new = SheetProtection {
            on: false,
            password: None,
            ..s.protection.clone()
        };
        self.protect_sheet(sheet, new).map(|()| true)
    }

    pub fn protect_book(&mut self, password: &str) -> Result<(), BookError> {
        let new = BookProtection {
            structure: true,
            password: Password::new(password),
            ..self.workbook().protection.clone()
        };
        Ok(self.apply(
            "Protect workbook",
            &[SheetOp::SetBookProtection(Box::new(new))],
        )?)
    }

    /// `false` if `password` is not the one.
    pub fn unprotect_book(&mut self, password: &str) -> Result<bool, BookError> {
        if !self.workbook().protection.opens(password) {
            return Ok(false);
        }
        let op = SheetOp::SetBookProtection(Box::default());
        self.apply("Unprotect workbook", &[op])?;
        Ok(true)
    }

    pub fn is_protected(&self, sheet: usize) -> bool {
        self.sheet(sheet).is_some_and(|s| s.protection.on)
    }

    /// Whether people may do this on a sheet now.
    pub fn lets(&self, sheet: usize, what: Permission) -> bool {
        self.sheet(sheet).is_none_or(|s| s.protection.lets(what))
    }

    pub fn can_edit(&self, sheet: usize, at: CellRef) -> bool {
        let s = self.sheet(sheet);
        s.is_none_or(|s| self.opened().lets(self.workbook(), s, at))
    }

    /// Why the cell cannot be changed; `None` if it can.
    pub(crate) fn locked(&self, sheet: usize, at: CellRef) -> Option<Locked> {
        if self.can_edit(sheet, at) {
            return None;
        }
        let s = self.sheet(sheet)?;
        Some(match s.protection.edit_range(at) {
            Some(_) => Locked::Range,
            None => Locked::Whole,
        })
    }

    /// Opens the ranges for editing around a cell that this password fits.
    pub(crate) fn open_ranges(&mut self, sheet: usize, at: CellRef, password: &str) -> bool {
        let Some(s) = self.sheet(sheet) else {
            return false;
        };
        let ranges = s.protection.edit_ranges.iter();
        let fits: Vec<Password> = ranges
            .filter(|r| r.ranges.iter().any(|r| r.contains(at)))
            .filter_map(|r| r.password.clone().filter(|p| p.fits(password)))
            .collect();
        let any = !fits.is_empty();
        self.opened_mut().0.extend(fits);
        any
    }

    /// Whether the cell can be selected.
    pub(crate) fn can_select(&self, sheet: usize, at: CellRef) -> bool {
        let Some(s) = self.sheet(sheet).filter(|s| s.protection.on) else {
            return true;
        };
        s.protection
            .permits(match is_unlocked(self.workbook(), s, at) {
                true => Permission::SelectUnlocked,
                false => Permission::SelectLocked,
            })
    }

    /// Whether the formula of the cell is kept secret.
    pub fn hides_formula(&self, sheet: usize, at: CellRef) -> bool {
        self.is_protected(sheet)
            && self.cell_style(sheet, at).formula_hidden
            && self.cell(sheet, at).is_some_and(|c| c.formula.is_some())
    }

    /// The text of the formula bar, empty for a secret formula.
    pub(crate) fn shown_text(&self, sheet: usize, at: CellRef) -> String {
        match self.hides_formula(sheet, at) {
            true => String::new(),
            false => self.edit_text(sheet, at),
        }
    }

    /// Sets whether cells are locked and their formulas hidden once the
    /// sheet is protected.
    pub fn set_locked(
        &mut self,
        sheet: usize,
        ranges: &[Rect],
        locked: Option<bool>,
        hidden: Option<bool>,
    ) -> Result<(), BookError> {
        self.format_ranges(sheet, ranges, "Protection", |s| {
            s.unlocked = locked.map_or(s.unlocked, |l| !l);
            s.formula_hidden = hidden.unwrap_or(s.formula_hidden);
        })
    }

    /// The next cell that can be changed on a protected sheet, row by row
    /// and around its end; `None` if there is none.
    pub(crate) fn next_unlocked(&self, sheet: usize, at: CellRef, back: bool) -> Option<CellRef> {
        let s = self.sheet(sheet)?;
        let wb = self.workbook();
        let free = |p: &&CellRef| is_unlocked(wb, s, **p);
        let after = CellRef {
            col: at.col + 1,
            ..at
        };
        match back {
            false => {
                let mut rest = s.cells.range(after..).chain(s.cells.range(..=at));
                rest.find(|(p, _)| free(p)).map(|(p, _)| *p)
            }
            true => {
                let before = s.cells.range(..at).rev();
                let mut rest = before.chain(s.cells.range(at..).rev());
                rest.find(|(p, _)| free(p)).map(|(p, _)| *p)
            }
        }
    }
}
