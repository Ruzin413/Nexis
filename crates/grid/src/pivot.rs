//! Pivot tables in the book. The model works them out; here they become undo
//! steps, with columns wide enough to read them.

use ed_model::sheet::{
    Cell, CellRange, CellRef, CellValue, Pivot, Sheet, SheetPart, Style, same_name,
};
use ed_model::sheet_ops::{
    MAX_COLS, PivotUpdate, SheetOp, ShowFn, create_table, new_pivot, refresh_all, refresh_pivot,
    remove_pivot, update_pivot,
};

use crate::book::{Book, BookError, DEFAULT_COL_WIDTH, rewrite_formula, sheet_index, style_id};
use crate::format::show;
use crate::nav::Rect;

/// Where a new pivot table goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PivotPlace {
    /// On a sheet of its own, before this one.
    NewSheet(usize),
    At(usize, CellRef),
}

/// Whether a pivot table was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum PivotDone {
    Done,
    /// It would cover cells with content; ask before that.
    Covers,
}

/// The widest a column gets by itself.
const WIDEST: f64 = 40.0;

/// The text of a value in the names a pivot table makes.
fn shown(value: &CellValue, format: &str, date1904: bool) -> String {
    show(value, format, date1904).text.unwrap_or_default()
}

const SHOW: ShowFn = shown;

/// The cells as the source of a pivot table: `Data!$A$1:$D$9`.
fn address(sheet: &str, r: Rect) -> String {
    let mut chars = sheet.chars();
    let simple = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && sheet.chars().all(|c| c.is_ascii_alphabetic() || c == '_');
    let name = match simple {
        true => sheet.to_owned(),
        false => format!("'{}'", sheet.replace('\'', "''")),
    };
    let corner = |at: CellRef| format!("${}${}", ed_formula::column_name(at.col), at.row + 1);
    let last = CellRef {
        row: r.bottom,
        col: r.right,
    };
    format!("{name}!{}:{}", corner(r.top_left()), corner(last))
}

/// Widens columns for what the pivot table writes, as Excel does.
fn widths(s: &Sheet, sheet: usize, r: CellRange, date1904: bool, styles: &[Style]) -> Vec<SheetOp> {
    let mut out = Vec::new();
    // The first rows tell enough about a long one.
    let bottom = r.bottom.min(r.top.saturating_add(2000));
    let mut needed: std::collections::BTreeMap<u32, f64> = Default::default();
    let from = CellRef { row: r.top, col: 0 };
    let to = CellRef {
        row: bottom,
        col: u32::MAX,
    };
    for (at, cell) in s.cells.range(from..=to).filter(|(at, _)| r.contains(**at)) {
        let style = styles.get(cell.style.0 as usize);
        let (format, indent) = style.map_or(("", 0), |s| (s.number_format.as_str(), s.indent));
        let text = shown(&cell.value, format, date1904);
        // The buttons of the names stand beside the text.
        let extra = match cell.value {
            CellValue::Text(_) if at.row == r.top => 5.0,
            CellValue::Text(_) => 3.5,
            _ => 1.5,
        };
        let width = letters(&text) + extra + f64::from(indent);
        let most = needed.entry(at.col).or_insert(0.0);
        *most = most.max(width.min(WIDEST));
    }
    for (col, width) in needed {
        let now = s.col_widths.get(&col).copied().unwrap_or(DEFAULT_COL_WIDTH);
        if width > now {
            out.push(SheetOp::SetColWidth {
                sheet,
                col,
                width: Some(width),
            });
        }
    }
    out
}

/// About how many digits wide a text is; signs above and below letters take
/// no room.
fn letters(text: &str) -> f64 {
    let wide = |c: char| match u32::from(c) {
        0x300..=0x36f | 0x200b..=0x200f | 0x941..=0x948 | 0x94d | 0x900..=0x902 => 0.0,
        0x1100.. => 2.0,
        _ if c.is_uppercase() => 1.2,
        _ => 1.0,
    };
    text.chars().map(wide).sum()
}

impl Book {
    /// The pivot table `at` is in, its filters included.
    pub fn pivot_of(&self, sheet: usize, at: CellRef) -> Option<&Pivot> {
        let pivots = &self.sheet(sheet)?.pivots;
        pivots.iter().find(|p| p.full_range().contains(at))
    }

    pub fn pivot(&self, sheet: usize, id: u32) -> Option<&Pivot> {
        self.sheet(sheet)?.pivots.iter().find(|p| p.id == id)
    }

    /// What a pivot table of the selection would be made from: the table, or
    /// the cells around it.
    pub fn pivot_source(&self, sheet: usize, sel: Rect) -> String {
        if let Some(t) = self.table_of(sheet, sel.top_left()) {
            return t.name.clone();
        }
        let (r, _) = self.table_guess(sheet, sel);
        let name = self.sheet(sheet).map_or("", |s| s.name.as_str());
        address(name, r)
    }

    /// An empty place beside a list, for a pivot table on the same sheet.
    pub fn place_beside(&self, sheet: usize, list: Rect) -> CellRef {
        let near = Rect {
            left: list.right + 2,
            right: list.right + 9,
            ..list
        };
        let col = match self.is_blank(sheet, near) {
            true => near.left,
            false => self.extent(sheet).1 + 1,
        };
        CellRef {
            row: list.top,
            col: col.min(MAX_COLS - 1),
        }
    }

    /// Cells with their sheet, as the source of a pivot table is written.
    pub fn source_address(&self, sheet: usize, r: Rect) -> String {
        address(self.sheet(sheet).map_or("", |s| s.name.as_str()), r)
    }

    /// Lets a pivot table read other data. Its fields follow their names.
    pub fn move_pivot_source(
        &mut self,
        sheet: usize,
        id: u32,
        source: &str,
    ) -> Result<(), BookError> {
        self.transact("Change the data", |tx| {
            let wb = &tx.doc().wb;
            let mut pivots = wb.sheets.get(sheet).map(|s| s.pivots.clone());
            for p in pivots.iter_mut().flatten().filter(|p| p.id == id) {
                source.clone_into(&mut p.source);
            }
            let part = SheetPart::Pivots(pivots.unwrap_or_default());
            tx.apply(&SheetOp::SetPart { sheet, part })?;
            let update = refresh_pivot(&tx.doc().wb, sheet, id, SHOW);
            let update = update.map_err(BookError::Refused)?;
            if update.overwrites {
                return Err(BookError::Refused(
                    "With this data the pivot table would cover other cells",
                ));
            }
            for op in &update.ops {
                tx.apply(op)?;
            }
            Ok(())
        })
    }

    /// Makes a pivot table without any fields. Returns its sheet and id.
    pub fn create_pivot(
        &mut self,
        source: &str,
        place: PivotPlace,
    ) -> Result<(usize, u32), BookError> {
        // Typed names of tables count without case.
        let tables = self.workbook().sheets.iter().flat_map(|s| &s.tables);
        let mut named = tables.filter(|t| same_name(&t.name, source.trim()));
        let source = named.next().map_or(source.trim(), |t| &t.name).to_owned();
        let taken = |n: &str| sheet_index(self.workbook(), n).is_some();
        let mut free = (1..).map(|i| format!("Sheet{i}")).filter(|n| !taken(n));
        let name = free.next().unwrap_or_default();
        self.transact("Create a pivot table", |tx| {
            let (sheet, at) = match place {
                PivotPlace::NewSheet(before) => {
                    let index = before.min(tx.doc().wb.sheets.len());
                    tx.apply(&SheetOp::add_sheet(index, name))?;
                    (index, CellRef { row: 2, col: 0 })
                }
                PivotPlace::At(sheet, at) => (sheet, at),
            };
            let wb = &tx.doc().wb;
            let pivot = new_pivot(wb, &source, at).map_err(BookError::Refused)?;
            let id = pivot.id;
            let update = update_pivot(wb, sheet, pivot, SHOW).map_err(BookError::Refused)?;
            if update.overwrites {
                return Err(BookError::Refused(
                    "There is something in this cell already. Choose an empty place",
                ));
            }
            for op in &update.ops {
                tx.apply(op)?;
            }
            Ok((sheet, id))
        })
    }

    /// Gives a pivot table other fields, a filter or a form, and works it
    /// out anew. With `cover` it may write over cells below and beside it.
    pub fn change_pivot(
        &mut self,
        label: &str,
        sheet: usize,
        pivot: Pivot,
        cover: bool,
    ) -> Result<PivotDone, BookError> {
        let id = pivot.id;
        let update = update_pivot(self.workbook(), sheet, pivot, SHOW);
        self.write_pivot(label, sheet, id, update.map_err(BookError::Refused)?, cover)
    }

    fn write_pivot(
        &mut self,
        label: &str,
        sheet: usize,
        id: u32,
        update: PivotUpdate,
        cover: bool,
    ) -> Result<PivotDone, BookError> {
        if update.overwrites && !cover {
            return Ok(PivotDone::Covers);
        }
        self.transact(label, |tx| {
            for op in &update.ops {
                tx.apply(op)?;
            }
            let wb = &tx.doc().wb;
            let Some(s) = wb.sheets.get(sheet) else {
                return Ok(());
            };
            let Some(p) = s.pivots.iter().find(|p| p.id == id) else {
                return Ok(());
            };
            for op in widths(s, sheet, p.full_range(), wb.date1904, &wb.styles) {
                tx.apply(&op)?;
            }
            Ok(())
        })?;
        Ok(PivotDone::Done)
    }

    /// Changes how a pivot table looks, without working it out again.
    pub fn restyle_pivot(
        &mut self,
        sheet: usize,
        id: u32,
        f: impl FnOnce(&mut Pivot),
    ) -> Result<(), BookError> {
        let Some(mut pivots) = self.sheet(sheet).map(|s| s.pivots.clone()) else {
            return Ok(());
        };
        if let Some(p) = pivots.iter_mut().find(|p| p.id == id) {
            f(p);
        }
        let part = SheetPart::Pivots(pivots);
        Ok(self.apply("Pivot table look", &[SheetOp::SetPart { sheet, part }])?)
    }

    /// Reads the data of a pivot table again.
    pub fn refresh_pivot(
        &mut self,
        sheet: usize,
        id: u32,
        cover: bool,
    ) -> Result<PivotDone, BookError> {
        let update = refresh_pivot(self.workbook(), sheet, id, SHOW);
        let update = update.map_err(BookError::Refused)?;
        self.write_pivot("Refresh", sheet, id, update, cover)
    }

    /// Refreshes every pivot table of the workbook. Says which could not be.
    pub fn refresh_pivots(&mut self) -> Result<Vec<String>, BookError> {
        let (update, refused) = refresh_all(self.workbook(), SHOW);
        self.apply("Refresh all", &update.ops)?;
        let say = |(name, why): (String, &str)| format!("{name}: {why}");
        Ok(refused.into_iter().map(say).collect())
    }

    pub fn remove_pivot(&mut self, sheet: usize, id: u32) -> Result<(), BookError> {
        let ops = remove_pivot(self.workbook(), sheet, id).map_err(BookError::Refused)?;
        Ok(self.apply("Delete the pivot table", &ops)?)
    }

    /// Lists the records behind a result on a new sheet, as a table. Returns
    /// that sheet.
    pub fn pivot_details(
        &mut self,
        sheet: usize,
        id: u32,
        row: usize,
        column: usize,
    ) -> Result<usize, BookError> {
        let gone = BookError::Refused("There are no records behind this cell");
        let date1904 = self.workbook().date1904;
        let pivot = self.pivot(sheet, id);
        let Some(found) = pivot.and_then(|p| p.records(row, column, date1904)) else {
            return Err(gone);
        };
        if found.rows.is_empty() {
            return Err(gone);
        }
        let taken = |n: &str| sheet_index(self.workbook(), n).is_some();
        let mut names = (1..).map(|i| format!("Details{i}")).filter(|n| !taken(n));
        let name = names.next().unwrap_or_default();
        self.transact("Show details", |tx| {
            tx.apply(&SheetOp::add_sheet(sheet, name))?;
            let mut styles = Vec::with_capacity(found.formats.len());
            for format in &found.formats {
                styles.push(match format.is_empty() {
                    true => Default::default(),
                    false => style_id(
                        tx,
                        &Style {
                            number_format: format.clone(),
                            ..Style::default()
                        },
                    )?,
                });
            }
            let mut put = |row: usize, col: usize, value: CellValue, style| {
                let at = CellRef {
                    row: row as u32,
                    col: col as u32,
                };
                let cell = Some(Cell {
                    value,
                    style,
                    ..Cell::default()
                });
                tx.apply(&SheetOp::SetCell { sheet, at, cell })
            };
            for (col, name) in found.names.iter().enumerate() {
                put(0, col, CellValue::Text(name.clone()), Default::default())?;
            }
            for (row, values) in found.rows.iter().enumerate() {
                for (col, value) in values.iter().enumerate() {
                    if *value != CellValue::Empty {
                        put(row + 1, col, value.clone(), styles[col])?;
                    }
                }
            }
            let wb = &tx.doc().wb;
            let range = CellRange {
                top: 0,
                left: 0,
                bottom: found.rows.len() as u32,
                right: found.names.len().max(1) as u32 - 1,
            };
            let table = create_table(wb, sheet, range, true, rewrite_formula);
            for op in table.map_err(BookError::Refused)? {
                tx.apply(&op)?;
            }
            let wb = &tx.doc().wb;
            for op in widths(&wb.sheets[sheet], sheet, range, date1904, &wb.styles) {
                tx.apply(&op)?;
            }
            Ok(sheet)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_are_written_as_in_formulas() {
        let r = Rect::spanning(CellRef { row: 0, col: 0 }, CellRef { row: 8, col: 27 });
        assert_eq!(address("Data", r), "Data!$A$1:$AB$9");
        assert_eq!(address("My data", r), "'My data'!$A$1:$AB$9");
        assert_eq!(address("It's", r), "'It''s'!$A$1:$AB$9");
        assert_eq!(address("बिक्री", r), "'बिक्री'!$A$1:$AB$9");
        assert_eq!(address("A1", r), "'A1'!$A$1:$AB$9");
    }

    #[test]
    fn nepali_words_are_as_wide_as_they_look() {
        assert_eq!(letters("abc"), 3.0);
        assert_eq!(letters("की"), 2.0);
        assert_eq!(letters("कु"), 1.0);
    }
}
