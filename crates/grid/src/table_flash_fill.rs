//! Flash Fill in the sheet: the filled cells of a column are the examples,
//! the cells beside them what they are made from.

use ed_model::sheet::{CellRef, CellValue};
use gpui::Context;

use crate::book::Book;
use crate::entry::Entry;
use crate::nav::Rect;
use crate::table_flash::{MOST_COLS, Recipe};
use crate::view::{SheetView, short_message};

/// Examples that are looked at together; more make it slow and say little.
const MOST_EXAMPLES: usize = 8;

/// A row of the list: its number and the texts beside the column.
type Line = (u32, Vec<String>);

/// A recipe for all examples. It is made from the first ones and checked on
/// the others; one that it gets wrong joins the ones it is made from.
fn recipe_for(examples: &[(Vec<String>, String)]) -> Option<Recipe> {
    let mut taken: Vec<(Vec<String>, String)> = examples.iter().take(2).cloned().collect();
    loop {
        let recipe = Recipe::find(&taken)?;
        let wrong = |(row, wanted): &&(Vec<String>, String)| {
            recipe.make(row).as_deref() != Some(wanted.as_str())
        };
        match examples.iter().find(wrong) {
            None => return Some(recipe),
            Some(e) if taken.len() < MOST_EXAMPLES && !taken.contains(e) => taken.push(e.clone()),
            Some(_) => return None,
        }
    }
}

impl Book {
    /// Fills the empty cells of the column of `sel` as the filled ones show
    /// how. Only the selected rows, when there are several. Returns how many
    /// cells got something.
    pub fn flash_fill(&mut self, sheet: usize, sel: Rect) -> Result<usize, String> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(0);
        };
        let col = sel.left;
        if sel.cols() > 1 {
            return Err("Select cells of one column only".into());
        }
        let in_table = s.table_at(sel.top_left()).is_some();
        let (table, header) = match s.table_at(sel.top_left()) {
            Some(t) => (Rect::from(t.data()), false),
            None => {
                let from = Rect::cell(sel.top_left());
                self.table_at(sheet, from)
            }
        };
        let mut data = table;
        data.top += u32::from(header);
        // The nearest columns, those to the left first.
        let left = (data.left..=data.right).filter(|c| *c < col).rev();
        let right = (data.left..=data.right).filter(|c| *c > col);
        let mut beside: Vec<u32> = left.chain(right).take(MOST_COLS).collect();
        beside.sort_unstable();
        if beside.is_empty() {
            return Err("There is nothing beside this column to fill it from".into());
        }
        let text = |row, col| {
            self.shown(sheet, CellRef { row, col })
                .text
                .unwrap_or_default()
        };
        let (mut examples, mut texts) = (Vec::new(), Vec::new());
        let mut empty: Vec<Line> = Vec::new();
        for row in data.top..=data.bottom {
            let at = CellRef { row, col };
            let line: Vec<String> = beside.iter().map(|&c| text(row, c)).collect();
            if self.is_blank(sheet, Rect::cell(at)) {
                // The first row may be headings; it is filled when chosen.
                let wanted = match sel.rows() {
                    1 => row > table.top || header || in_table,
                    _ => (sel.top..=sel.bottom).contains(&row),
                };
                if wanted && !s.hidden_rows.contains(row) && line.iter().any(|t| !t.is_empty()) {
                    empty.push((row, line));
                }
            } else {
                examples.push((line, text(row, col)));
                texts.push(matches!(*self.value_at(sheet, at), CellValue::Text(_)));
            }
        }
        if examples.is_empty() {
            return Err("Type one or two examples in this column first".into());
        }
        if empty.is_empty() {
            return Err("There is no empty cell to fill beside the list".into());
        }
        // The first one may be a heading that nothing tells from the rows.
        let mut first = 0;
        let mut recipe = recipe_for(&examples);
        if recipe.is_none() && examples.len() > 1 {
            first = 1;
            recipe = recipe_for(&examples[1..]);
        }
        let recipe = recipe.ok_or("No pattern fits the examples. Correct one or type one more")?;
        // Digits stay text where the examples are texts, as in “007”.
        let as_text = texts[first..].iter().all(|t| *t);
        let date1904 = self.workbook().date1904;
        let entries: Vec<(CellRef, Entry)> = empty
            .iter()
            .filter_map(|(row, line)| {
                let made = recipe.make(line).filter(|t| !t.is_empty())?;
                let typed = (!as_text).then(|| crate::entry::parse_entry(&made, date1904).ok());
                let value = |text| Entry::Value {
                    value: CellValue::Text(text),
                    format: None,
                };
                let entry = typed.flatten().filter(|e| matches!(e, Entry::Value { .. }));
                Some((
                    CellRef { row: *row, col },
                    entry.unwrap_or_else(|| value(made)),
                ))
            })
            .collect();
        if entries.is_empty() {
            return Err("The examples fit no other row".into());
        }
        let count = entries.len();
        self.enter_all(sheet, "Flash Fill", entries)
            .map_err(|e| short_message(&e))?;
        Ok(count)
    }
}

impl SheetView {
    /// Fills the rest of a column after the examples in it.
    pub fn flash_fill(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let r = self.rect();
        match self.book.flash_fill(self.sheet, r) {
            Ok(count) => {
                self.after_book_change(cx);
                self.say_done(match count {
                    1 => "1 cell filled after your example".to_owned(),
                    n => format!("{n} cells filled after your examples"),
                });
            }
            Err(e) => self.message = Some(e),
        }
        self.done(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sheet of these rows, and its column `col` after filling it.
    fn filled(rows: &[&[&str]], col: u32) -> Result<Vec<String>, String> {
        let mut b = Book::new();
        for (row, texts) in (0..).zip(rows) {
            for (col, t) in (0..).zip(*texts) {
                if !t.is_empty() {
                    b.enter(0, CellRef { row, col }, t).unwrap();
                }
            }
        }
        b.flash_fill(0, Rect::cell(CellRef { row: 2, col }))?;
        let text = |row| b.shown(0, CellRef { row, col }).text.unwrap_or_default();
        let all = (0..rows.len() as u32).map(text).collect();
        assert!(b.undo());
        Ok(all)
    }

    #[test]
    fn one_example_fills_the_column() {
        let names: &[&[&str]] = &[
            &["Full name", ""],
            &["Ram Thapa", "Thapa, R."],
            &["Sita Rai", ""],
            &["हरि शर्मा", ""],
        ];
        // The heading of the column is left to the user.
        assert_eq!(
            filled(names, 1).unwrap(),
            ["", "Thapa, R.", "Rai, S.", "शर्मा, ह."]
        );
    }

    #[test]
    fn a_heading_is_no_example() {
        let rows: &[&[&str]] = &[
            &["Mail", "Who"],
            &["ram@valley.np", "ram"],
            &["sita.rai@hill.np", ""],
            &["om@x.org", ""],
        ];
        assert_eq!(filled(rows, 1).unwrap(), ["Who", "ram", "sita.rai", "om"]);
    }

    #[test]
    fn numbers_become_numbers_and_codes_stay_texts() {
        let mut b = Book::new();
        let rows = [("No. 12 a", "12"), ("No. 7 b", ""), ("No. 45 c", "")];
        for (row, (from, to)) in (0..).zip(rows) {
            b.enter(0, CellRef { row, col: 0 }, from).unwrap();
            if !to.is_empty() {
                b.enter(0, CellRef { row, col: 1 }, to).unwrap();
            }
        }
        let at = |row, col| Rect::cell(CellRef { row, col });
        assert_eq!(b.flash_fill(0, at(1, 1)), Ok(2));
        let value = |b: &Book, row, col| b.value_at(0, CellRef { row, col }).into_owned();
        assert_eq!(value(&b, 2, 1), CellValue::Number(45.0));
        // A text that looks like a number.
        for (row, code) in ["A-007", "B-012", "C-100"].iter().enumerate() {
            b.enter(
                0,
                CellRef {
                    row: row as u32,
                    col: 4,
                },
                code,
            )
            .unwrap();
        }
        b.enter(0, CellRef { row: 0, col: 5 }, "'007").unwrap();
        assert_eq!(b.flash_fill(0, at(1, 5)), Ok(2));
        assert_eq!(value(&b, 1, 5), CellValue::Text("012".into()));
    }

    #[test]
    #[ignore = "a measurement"]
    fn speed() {
        let mut b = Book::new();
        let rows = 100_000;
        let mut text = String::from("Ram Thapa\tThapa, R.\n");
        (1..rows).for_each(|n| text += &format!("First{n} Last{n}\t\n"));
        b.paste_text(0, &text, Rect::cell(CellRef { row: 0, col: 0 }))
            .unwrap();
        let start = std::time::Instant::now();
        let at = CellRef { row: 1, col: 1 };
        assert_eq!(b.flash_fill(0, Rect::cell(at)), Ok(rows - 1));
        println!("Flash Fill of {rows} rows: {:?}", start.elapsed());
    }

    #[test]
    fn it_says_why_it_cannot() {
        let nothing: &[&[&str]] = &[&["a", "b"], &["x y", ""], &["z w", ""]];
        assert!(filled(nothing, 1).unwrap_err().starts_with("No pattern"));
        let bare: &[&[&str]] = &[&["a", ""], &["b", ""], &["c", ""]];
        assert!(filled(bare, 1).unwrap_err().starts_with("Type one or two"));
    }
}
