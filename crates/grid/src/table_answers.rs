//! Data tables: the results of some formulas for a list of values, or for
//! every pair out of two lists. The first result holds the formula.

use ed_formula::{Area, CellAddr, DataTable};
use ed_model::sheet::CellRef;
use gpui::{Context, SharedString};

use crate::book::{Book, BookError};
use crate::entry::Entry;
use crate::form::{Control, Dialog, Row, text};
use crate::nav::Rect;
use crate::view::{SheetView, short_message};

const LABEL: &str = "Data table";

fn has_formula(book: &Book, sheet: usize, r: Rect) -> bool {
    let mut cells = book.cells_in(sheet, r);
    cells.any(|(_, c)| c.formula.is_some())
}

impl Book {
    /// Fills the cells of `all`, but for its first row and column, with what
    /// the formulas there give for the values there. `across` gets the values
    /// of the first row, `down` those of the first column.
    pub(crate) fn make_data_table(
        &mut self,
        sheet: usize,
        all: Rect,
        across: Option<CellRef>,
        down: Option<CellRef>,
    ) -> Result<(), BookError> {
        let refuse = |why| Err(BookError::Refused(why));
        if all.rows() < 2 || all.cols() < 2 {
            return refuse("Select the values, the formulas and the empty cells for the results");
        }
        let inputs = [across, down];
        if inputs == [None, None] {
            return refuse("Name the cell that gets the values");
        }
        if across == down || inputs.iter().flatten().any(|at| all.contains(*at)) {
            return refuse(
                "The cells that get the values have to be different cells outside the table",
            );
        }
        let inside = Rect {
            top: all.top + 1,
            left: all.left + 1,
            ..all
        };
        let line_above = Rect {
            bottom: all.top,
            left: all.left + 1,
            ..all
        };
        let line_beside = Rect {
            right: all.left,
            top: all.top + 1,
            ..all
        };
        let corner = Rect::cell(all.top_left());
        let (formulas, missing) = match (across, down) {
            (Some(_), Some(_)) => (corner, "The first cell of the table needs a formula"),
            (None, _) => (line_above, "The first row of the table needs a formula"),
            (_, None) => (line_beside, "The first column of the table needs a formula"),
        };
        if !has_formula(self, sheet, formulas) {
            return refuse(missing);
        }
        let cell = |at: CellRef| CellAddr::new(sheet as u32, at.row, at.col);
        let table = DataTable {
            area: Area {
                sheet: sheet as u32,
                first_row: inside.top,
                first_col: inside.left,
                last_row: inside.bottom,
                last_col: inside.right,
            },
            row_input: across.map(cell),
            col_input: down.map(cell),
        };
        let Some(formula) = table.formula() else {
            return refuse(missing);
        };
        // The results look like the formula they come from.
        let code = |book: &Book, at: CellRef| book.cell_style(sheet, at).number_format.clone();
        let mut codes: Vec<(Rect, String)> = match (across, down) {
            (Some(_), Some(_)) => vec![(inside, code(self, all.top_left()))],
            (None, _) => (inside.left..=inside.right)
                .map(|col| {
                    let line = Rect {
                        left: col,
                        right: col,
                        ..inside
                    };
                    (line, code(self, CellRef { row: all.top, col }))
                })
                .collect(),
            (_, None) => (inside.top..=inside.bottom)
                .map(|row| {
                    let line = Rect {
                        top: row,
                        bottom: row,
                        ..inside
                    };
                    (line, code(self, CellRef { row, col: all.left }))
                })
                .collect(),
        };
        codes.retain(|(_, code)| !crate::format::is_general(code));
        codes.dedup_by(|b, a| {
            let same = a.1 == b.1;
            if same {
                a.0.right = b.0.right;
                a.0.bottom = b.0.bottom;
            }
            same
        });
        self.as_one(LABEL, |book| {
            book.clear(sheet, inside)?;
            book.enter_all(
                sheet,
                LABEL,
                vec![(inside.top_left(), Entry::Formula(formula))],
            )?;
            for (r, code) in codes {
                book.format_ranges(sheet, &[r], LABEL, |s| s.number_format.clone_from(&code))?;
            }
            Ok(())
        })
    }
}

struct Answers {
    sheet: usize,
}

const ALL: usize = 0;
const DOWN: usize = 1;
const ACROSS: usize = 2;

impl Dialog for Answers {
    fn title(&self) -> SharedString {
        "Results for a list of values".into()
    }

    fn confirm(&self) -> &'static str {
        "Fill in"
    }

    fn beside(&self) -> bool {
        true
    }

    fn ranges(&self) -> &'static [usize] {
        &[ALL, DOWN, ACROSS]
    }

    fn first(&self) -> usize {
        DOWN
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![
            Row::new("The whole table", [ALL]),
            Row::new("First column into", [DOWN]),
            Row::new("First row into", [ACROSS]),
        ]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let here = |i: usize| -> Result<Option<Rect>, String> {
            let typed = text(controls, i, cx);
            if typed.trim().is_empty() {
                return Ok(None);
            }
            let named = view.book.cells_named(self.sheet, &typed);
            match named.filter(|(s, _)| *s == self.sheet) {
                Some((_, r)) => Ok(Some(r)),
                None => Err(format!("{} is no cell of this sheet", typed.trim())),
            }
        };
        let input = |i: usize| -> Result<Option<CellRef>, String> {
            match here(i)? {
                Some(r) if r.rows() > 1 || r.cols() > 1 => {
                    Err("The values can go into one cell only".into())
                }
                r => Ok(r.map(|r| r.top_left())),
            }
        };
        let all = here(ALL)?.ok_or("Select the cells of the table")?;
        let (down, across) = (input(DOWN)?, input(ACROSS)?);
        let made = view.book.make_data_table(self.sheet, all, across, down);
        made.map_err(|e| short_message(&e))?;
        view.sel.select_rect(all);
        view.after_book_change(cx);
        Ok(())
    }
}

impl SheetView {
    /// Asks for a table of values and the cells they go into.
    pub fn open_data_table(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let selected = self.rect();
        let all = match selected.rows() > 1 && selected.cols() > 1 {
            true => selected,
            false => self.book.region(self.sheet, self.sel.active),
        };
        let controls = vec![
            self.new_field(&all.name(), "D1:F9", cx),
            self.new_field("", "a cell, such as B1", cx),
            self.new_field("", "a cell, such as B2", cx),
        ];
        let form = Answers { sheet: self.sheet };
        self.open_form(form, controls, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::sheet::CellValue;

    fn at(row: u32, col: u32) -> CellRef {
        CellRef { row, col }
    }

    fn rect(top: u32, left: u32, bottom: u32, right: u32) -> Rect {
        Rect {
            top,
            left,
            bottom,
            right,
        }
    }

    /// Price B1, count B2, both D1; three prices below D1, two counts beside.
    fn book() -> Book {
        let mut b = Book::new();
        for (row, col, text) in [
            (0, 1, "100"),
            (1, 1, "3"),
            (0, 3, "=B1*B2"),
            (1, 3, "10"),
            (2, 3, "20"),
            (3, 3, "30"),
            (0, 4, "5"),
            (0, 5, "7"),
        ] {
            b.enter(0, at(row, col), text).unwrap();
        }
        b.format_ranges(0, &[rect(0, 3, 0, 3)], "Format", |s| {
            s.number_format = "#,##0.00".into()
        })
        .unwrap();
        b
    }

    fn number(b: &Book, row: u32, col: u32) -> f64 {
        match &*b.value_at(0, at(row, col)) {
            CellValue::Number(n) => *n,
            other => panic!("{other:?} in {row}, {col}"),
        }
    }

    #[test]
    fn every_pair_of_two_lists() {
        let mut b = book();
        b.enter(0, at(2, 5), "in the way").unwrap();
        let before = b.steps();
        let all = rect(0, 3, 3, 5);
        b.make_data_table(0, all, Some(at(1, 1)), Some(at(0, 1)))
            .unwrap();
        assert_eq!([number(&b, 1, 4), number(&b, 3, 4)], [50.0, 150.0]);
        assert_eq!([number(&b, 2, 5), number(&b, 3, 5)], [140.0, 210.0]);
        assert_eq!(b.cell_style(0, at(3, 5)).number_format, "#,##0.00");
        // It follows later changes of the lists and of the formula.
        b.enter(0, at(3, 3), "40").unwrap();
        assert_eq!(number(&b, 3, 5), 280.0);
        b.enter(0, at(0, 3), "=B1+B2").unwrap();
        assert_eq!(number(&b, 3, 5), 47.0);
        b.undo();
        b.undo();
        assert_eq!(b.steps(), before + 1);
        b.undo();
        assert_eq!(
            *b.value_at(0, at(2, 5)),
            CellValue::Text("in the way".into())
        );
        assert_eq!(*b.value_at(0, at(1, 4)), CellValue::Empty);
        b.redo();
        assert_eq!(number(&b, 3, 5), 210.0);
    }

    #[test]
    fn one_list_and_what_is_refused() {
        let mut b = book();
        // The first column holds values, the first row needs the formulas.
        let all = rect(0, 3, 3, 5);
        let refused = |b: &mut Book, all, across, down| {
            b.make_data_table(0, all, across, down)
                .unwrap_err()
                .to_string()
        };
        assert!(refused(&mut b, all, None, Some(at(0, 1))).contains("first row"));
        assert!(refused(&mut b, all, None, None).contains("Name the cell"));
        assert!(refused(&mut b, all, None, Some(at(2, 4))).contains("outside"));
        assert!(refused(&mut b, rect(0, 3, 0, 5), None, Some(at(0, 1))).contains("Select"));
        b.enter(0, at(0, 4), "=B1*B2").unwrap();
        b.enter(0, at(0, 5), "=B1+B2").unwrap();
        b.make_data_table(0, all, None, Some(at(0, 1))).unwrap();
        assert_eq!([number(&b, 3, 4), number(&b, 3, 5)], [90.0, 33.0]);
    }
}
