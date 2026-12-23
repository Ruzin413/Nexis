//! Cells that go to another workbook: a small workbook of their own, with
//! formulas, rules, notes and all, in the places they had.

use ed_formula::{Expr, parse, visit_parts};
use ed_model::sheet::{CellRange, CellRef, CellValue, Sheet, Style, StyleId, Workbook};

use crate::book::Book;
use crate::clip::{Clip, copy};
use crate::nav::Rect;

/// Of a copy that others can have whole.
const MOST_CELLS: usize = 200_000;

/// Whether a formula is only about cells of its own sheet.
fn stays(formula: &str) -> bool {
    let Ok(expr) = parse(formula) else {
        return false;
    };
    let mut away = false;
    visit_parts(&expr, &mut |e| {
        away |= match e {
            Expr::Name(_) | Expr::Table(_) => true,
            Expr::Ref(r) => r.sheet.is_some(),
            _ => false,
        };
    });
    !away
}

impl Book {
    /// The copied cells as a workbook. What their formulas say of other
    /// sheets, tables and names stays as the value it had.
    pub fn part(&self, clip: &Clip) -> Option<Workbook> {
        let from = self.sheet(clip.sheet)?;
        if clip.cells.len() > MOST_CELLS {
            return None;
        }
        let area = CellRange::from(clip.rect);
        let mut sheet = Sheet {
            name: "Copy".into(),
            col_widths: from.col_widths.clone(),
            col_styles: from.col_styles.clone(),
            row_styles: from.row_styles.clone(),
            hidden_rows: from.hidden_rows.clone(),
            merges: from.merges.clone(),
            filter: from.filter.clone(),
            rules: from.rules.clone(),
            validations: from.validations.clone(),
            links: from.links.clone(),
            ..Sheet::default()
        };
        sheet.spot.active = clip.rect.top_left();
        sheet.spot.areas = vec![area];
        for (at, cell) in self.cells_in(clip.sheet, clip.rect) {
            let mut cell = cell.clone();
            if cell.formula.as_deref().is_some_and(|f| !stays(f)) {
                cell.formula = None;
                cell.spill = None;
            }
            sheet.cells.insert(*at, cell);
        }
        let notes = from.comments.iter().filter(|c| area.contains(*c.0));
        sheet.comments = notes.map(|(at, c)| (*at, c.clone())).collect();
        sheet.rules.retain_mut(|r| {
            let near = r.ranges.iter().any(|r| r.intersects(&area));
            near && r.formulas_mut().into_iter().all(|f| stays(f))
        });
        sheet.validations.retain_mut(|v| {
            let near = v.ranges.iter().any(|r| r.intersects(&area));
            near && v.formulas_mut().into_iter().all(|f| stays(f))
        });
        let wb = self.workbook();
        Some(Workbook {
            sheets: vec![sheet],
            styles: wb.styles.clone(),
            date1904: wb.date1904,
            theme: wb.theme,
            design: wb.design.clone(),
            cell_styles: wb.cell_styles.clone(),
            ..Workbook::default()
        })
    }

    /// Cells of another workbook, ready to be pasted here in every way.
    pub fn clip_from_part(&self, sheet: usize, part: &Workbook) -> Option<Clip> {
        let theirs = part.sheets.first()?;
        let area = theirs.spot.areas.first().copied();
        let area = area.unwrap_or_else(|| CellRange::from(Rect::cell(theirs.spot.active)));
        if !area.is_valid() {
            return None;
        }
        let rect = Rect {
            top: area.top,
            left: area.left,
            bottom: area.bottom,
            right: area.right,
        };
        let book = Book::from_workbook(part.clone());
        let mut clip = copy(&book, 0, rect, false);
        // Results from there: here a formula may see other cells, and is
        // reckoned anew.
        let rows: Vec<u32> = clip.cells.iter().map(|c| clip.source_row(c.0)).collect();
        for ((_, c, cell), row) in clip.cells.iter_mut().zip(rows) {
            let at = CellRef {
                row,
                col: rect.left + *c,
            };
            if let Some(own) = theirs.cells.get(&at)
                && own.value != CellValue::Empty
            {
                cell.value = own.value.clone();
            }
        }
        let mut ids: std::collections::HashMap<StyleId, StyleId> = Default::default();
        let mut new = Vec::new();
        for (_, _, cell) in &mut clip.cells {
            cell.style = *ids.entry(cell.style).or_insert_with(|| {
                let style = self.at_home(&book, book.style(cell.style));
                let all = self.workbook().styles.iter().chain(&new);
                let known = all.clone().position(|s| *s == style);
                let id = known.unwrap_or_else(|| all.count());
                if known.is_none() {
                    new.push(style);
                }
                StyleId(id as u32)
            });
        }
        clip.styles = new;
        clip.sheet = sheet;
        clip.outside = true;
        Some(clip)
    }

    /// A style of another workbook as it looks there.
    fn at_home(&self, theirs: &Book, style: &Style) -> Style {
        let mut s = style.clone();
        let (name, size) = theirs.font_of(style);
        let (own, points) = self.default_font();
        s.font_name = Some(name.to_owned()).filter(|n| n != own);
        s.font_size = Some(size).filter(|s| *s != points);
        // The colors are told; those of the theme may be others here.
        if self.workbook().theme != theirs.workbook().theme {
            s.themed = Default::default();
        }
        let named = |n: &std::sync::Arc<str>| {
            let all = &self.workbook().cell_styles;
            all.iter().any(|c| *c.name == **n)
        };
        s.cell_style = s.cell_style.take().filter(named);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::sheet::{Allowed, Comment, Validation};

    fn at(row: u32, col: u32) -> CellRef {
        CellRef { row, col }
    }

    /// Everything a copy between workbooks has to bring, from memory and as
    /// another window reads it.
    #[test]
    fn cells_take_formulas_rules_and_notes_to_another_workbook() {
        let mut wb = Book::new().workbook().clone();
        wb.sheets.push(Sheet {
            name: "Other".into(),
            ..Sheet::default()
        });
        let area = CellRange {
            top: 1,
            left: 1,
            bottom: 2,
            right: 3,
        };
        let note = Comment::default();
        wb.sheets[0].comments.insert(at(1, 1), note.clone());
        let mut check = Validation::default();
        check.ranges = vec![area];
        check.kind = Allowed::Custom("B2>0".into());
        wb.sheets[0].validations.push(check);
        let mut book = Book::from_workbook(wb);
        for (cell, text) in [
            (at(1, 1), "4"),
            (at(1, 2), "=B2*2"),
            (at(1, 3), "=Other!A1+7"),
            (at(2, 1), "7"),
            (at(2, 2), "=SUM(B2:B3)"),
        ] {
            book.enter(0, cell, text).unwrap();
        }
        let look = |s: &mut Style| (s.bold, s.number_format) = (true, "0.000".into());
        let first = Rect::cell(at(1, 1));
        book.format_ranges(0, &[first], "Look", look).unwrap();
        let rect = Rect {
            top: 1,
            left: 1,
            bottom: 2,
            right: 3,
        };
        let part = book.part(&copy(&book, 0, rect, false)).unwrap();
        let file = ed_xlsx::open(&ed_xlsx::save_new(&part).unwrap()).unwrap().0;
        for part in [part, file] {
            let mut other = Book::new();
            // The styles there have other numbers.
            let red = |s: &mut Style| s.font_color = Some(0xFF0000);
            other.format_ranges(0, &[first], "Red", red).unwrap();
            let clip = other.clip_from_part(0, &part).unwrap();
            let dest = Rect::cell(at(11, 4));
            other.paste_clip(0, &clip, dest).unwrap();
            let cell = |r, c| other.cell(0, at(r, c)).unwrap();
            assert_eq!(cell(11, 5).formula.as_deref(), Some("E12*2"));
            assert_eq!(cell(11, 5).value, CellValue::Number(8.0));
            assert_eq!(cell(12, 5).formula.as_deref(), Some("SUM(E12:E13)"));
            assert_eq!(cell(12, 5).value, CellValue::Number(11.0));
            // The other sheet is not here: what it gave stays.
            let far = cell(11, 6);
            assert_eq!((&far.formula, &far.value), (&None, &CellValue::Number(7.0)));
            let style = other.cell_style(0, at(11, 4));
            assert!(style.bold && style.number_format == "0.000");
            assert_eq!(style.font_color, None);
            let sheet = other.sheet(0).unwrap();
            assert!(sheet.comments.contains_key(&at(11, 4)));
            let check = &sheet.validations[0];
            assert!(matches!(&check.kind, Allowed::Custom(f) if f == "E12>0"));
            assert_eq!(check.ranges[0].top, 11);
            assert!(other.paste_link(0, &clip, dest).is_err());
            assert!(other.undo());
            assert!(other.cell(0, at(11, 5)).is_none());
        }
    }
}
