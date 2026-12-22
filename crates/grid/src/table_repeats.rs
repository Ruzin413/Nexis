//! Remove Duplicates: finds the rows of a table that repeat an earlier one.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use ed_model::sheet::{CellRange, CellRef, CellValue};
use ed_model::sheet_ops::{SheetOp, resize_table, show_totals};
use gpui::{Context, SharedString};

use crate::book::{Book, BookError, empty_cell, rewrite_formula};
use crate::form::{Control, Dialog, Row, checked};
use crate::nav::{Rect, has_content};
use crate::view::{SheetView, short_message};

/// What counts as the same.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Alike {
    /// The columns of the sheet that are compared.
    pub cols: Vec<u32>,
    /// `Tea ` is the same as `tea`. The size of letters never counts.
    pub spaces_too: bool,
}

/// Two hashes of a row: that both are the same by chance does not happen.
pub(crate) fn mark(book: &Book, sheet: usize, row: u32, alike: &Alike) -> Option<[u64; 2]> {
    let mut hashers = [DefaultHasher::new(), DefaultHasher::new()];
    1u8.hash(&mut hashers[1]);
    let mut any = false;
    for &col in &alike.cols {
        let value = book.value_at(sheet, CellRef { row, col });
        for h in &mut hashers {
            match &*value {
                CellValue::Empty => 0u8.hash(h),
                CellValue::Number(n) => (1u8, (n + 0.0).to_bits()).hash(h),
                CellValue::Text(t) => {
                    let words = t.split_whitespace().collect::<Vec<_>>();
                    let t = match alike.spaces_too {
                        true => words.join(" ").to_lowercase(),
                        false => t.to_lowercase(),
                    };
                    match t.is_empty() {
                        true => 0u8.hash(h),
                        false => (2u8, t).hash(h),
                    }
                }
                CellValue::Bool(b) => (3u8, b).hash(h),
                CellValue::Error(e) => (4u8, e).hash(h),
            }
        }
        any |= !matches!(*value, CellValue::Empty);
    }
    any.then(|| hashers.map(|h| h.finish()))
}

impl Book {
    /// The rows of `data` that a filter or the user did not hide.
    fn rows_seen(&self, sheet: usize, data: Rect) -> Vec<u32> {
        let Some(s) = self.sheet(sheet) else {
            return Vec::new();
        };
        let last = s.cells.last_key_value().map_or(0, |(at, _)| at.row);
        (data.top..=data.bottom.min(last))
            .filter(|row| !s.hidden_rows.contains(*row))
            .collect()
    }

    /// The rows of `data` that repeat an earlier one. Hidden rows and rows
    /// without content are left alone.
    pub fn repeats(&self, sheet: usize, data: Rect, alike: &Alike) -> Vec<u32> {
        let mut seen = HashSet::new();
        let rows = self.rows_seen(sheet, data).into_iter();
        rows.filter(|&row| mark(self, sheet, row, alike).is_some_and(|m| !seen.insert(m)))
            .collect()
    }

    /// Takes rows out of `data`; the others move up. A table gets shorter.
    pub fn remove_rows_of(
        &mut self,
        sheet: usize,
        data: Rect,
        gone: &[u32],
    ) -> Result<(), BookError> {
        let rows = self.rows_seen(sheet, data);
        let (Some(&last), false) = (rows.last(), gone.is_empty()) else {
            return Ok(());
        };
        if self.merges_in(sheet, data).next().is_some() {
            return Err(BookError::Refused(
                "Rows with merged cells cannot be taken out. Unmerge them first",
            ));
        }
        let gone: HashSet<u32> = gone.iter().copied().collect();
        let data = Rect {
            bottom: last,
            ..data
        };
        let (out, stay): (Vec<u32>, Vec<u32>) = rows.iter().partition(|r| gone.contains(*r));
        let mut from: Vec<u32> = (0..data.rows()).collect();
        for (to, row) in rows.iter().zip(stay.iter().chain(&out)) {
            from[(to - data.top) as usize] = row - data.top;
        }
        let mut ops = self.reordered(sheet, data, from.clone());
        // What was moved to the end goes.
        let ends: Vec<u32> = rows[stay.len()..].to_vec();
        for &row in &ends {
            let line = Rect {
                top: data.top + from[(row - data.top) as usize],
                bottom: data.top + from[(row - data.top) as usize],
                ..data
            };
            let filled = self.cells_in(sheet, line).filter(|(_, c)| has_content(c));
            ops.extend(filled.map(|(at, c)| {
                let at = CellRef { row, ..*at };
                let cell = empty_cell(self.workbook(), sheet, at, c.style);
                SheetOp::SetCell { sheet, at, cell }
            }));
        }
        let table = self.table_of(sheet, data.top_left());
        let whole = table.filter(|t| {
            let all = Rect::from(t.data());
            let hidden = rows.len() != all.rows() as usize;
            (all.top, all.left, all.right) == (data.top, data.left, data.right) && !hidden
        });
        let table = whole.map(|t| (t.id, t.range, t.totals));
        let short = ends.len() as u32;
        self.transact("Remove duplicates", |tx| {
            let refused = BookError::Refused;
            if let Some((id, _, true)) = table {
                let wb = &tx.doc().wb;
                let ops = show_totals(wb, sheet, id, false, "Total", rewrite_formula);
                for op in ops.map_err(refused)? {
                    tx.apply(&op)?;
                }
            }
            ops.iter().try_for_each(|op| tx.apply(op))?;
            if let Some((id, range, totals)) = table {
                let range = CellRange {
                    bottom: range.bottom - u32::from(totals) - short,
                    ..range
                };
                let ops = resize_table(&tx.doc().wb, sheet, id, range, rewrite_formula);
                for op in ops.map_err(refused)? {
                    tx.apply(&op)?;
                }
                if totals {
                    let wb = &tx.doc().wb;
                    let ops = show_totals(wb, sheet, id, true, "Total", rewrite_formula);
                    for op in ops.map_err(refused)? {
                        tx.apply(&op)?;
                    }
                }
            }
            Ok(())
        })
    }
}

/// Columns the dialog shows at once.
const SHOWN: usize = 12;
const HEADER: usize = 0;
const SPACES: usize = 1;
const FIRST: usize = 2;

const ALL: usize = 0;
const NONE: usize = 1;
const BACK: usize = 2;
const ON: usize = 3;

struct Repeats {
    table: Rect,
    names: Vec<SharedString>,
    from: usize,
    gone: Vec<u32>,
    stay: usize,
}

impl Repeats {
    fn data(&self, controls: &[Control]) -> Rect {
        Rect {
            top: self.table.top + u32::from(checked(controls, HEADER)),
            ..self.table
        }
    }

    fn look(&mut self, view: &SheetView, controls: &[Control]) {
        let header = checked(controls, HEADER);
        self.names = view.column_names(self.table, header);
        let cols = (self.table.left..).zip(FIRST..controls.len());
        let alike = Alike {
            cols: cols
                .filter(|(_, i)| checked(controls, *i))
                .map(|(col, _)| col)
                .collect(),
            spaces_too: checked(controls, SPACES),
        };
        let data = self.data(controls);
        self.gone = view.book.repeats(view.sheet, data, &alike);
        self.stay = view.book.rows_seen(view.sheet, data).len() - self.gone.len();
    }
}

impl Dialog for Repeats {
    fn title(&self) -> SharedString {
        format!("Remove duplicates from {}", self.table.name()).into()
    }

    fn confirm(&self) -> &'static str {
        "Remove"
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        let mut rows = vec![
            Row::new("The first row is a header", [HEADER]),
            Row::new("Spaces do not count", [SPACES]),
            Row::new("Rows are the same when these columns are:", []),
        ];
        let names = self.names.iter().enumerate();
        let names = names.skip(self.from).take(SHOWN);
        rows.extend(names.map(|(i, name)| Row::new(name.clone(), [FIRST + i])));
        let found = match self.gone.len() {
            0 => "No row repeats another.".to_owned(),
            1 => format!("1 row repeats another and goes; {} stay.", self.stay),
            n => format!("{n} rows repeat others and go; {} stay.", self.stay),
        };
        rows.push(Row::new(found, []));
        rows
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        let mut out = vec![("All", ALL), ("None", NONE)];
        if self.from > 0 {
            out.push(("Previous", BACK));
        }
        if self.from + SHOWN < self.names.len() {
            out.push(("Next", ON));
        }
        out
    }

    fn changed(&mut self, view: &SheetView, controls: &mut Vec<Control>, _: usize) {
        self.look(view, controls);
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        controls: &mut Vec<Control>,
        which: usize,
        _: &mut Context<SheetView>,
    ) -> bool {
        match which {
            BACK => self.from = self.from.saturating_sub(SHOWN),
            ON => self.from += SHOWN,
            all_or_none => {
                for c in controls.iter_mut().skip(FIRST) {
                    *c = Control::Check(all_or_none == ALL);
                }
                self.look(view, controls);
            }
        }
        false
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        if (FIRST..controls.len()).all(|i| !checked(controls, i)) {
            return Err("Tick at least one column".into());
        }
        view.book
            .remove_rows_of(view.sheet, self.data(controls), &self.gone)
            .map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        view.message = Some(match self.gone.len() {
            0 => "No duplicates found".into(),
            1 => format!("1 duplicate removed, {} rows stay", self.stay),
            n => format!("{n} duplicates removed, {} rows stay", self.stay),
        });
        Ok(())
    }
}

impl SheetView {
    /// The columns of a table by their header, or by their letter.
    pub(crate) fn column_names(&self, table: Rect, header: bool) -> Vec<SharedString> {
        let name = |col| {
            let at = CellRef {
                row: table.top,
                col,
            };
            let name = crate::clip::cell_text(&self.book, self.sheet, at);
            match header && !name.trim().is_empty() {
                true => name.into(),
                false => format!("Column {}", ed_formula::column_name(col)).into(),
            }
        };
        (table.left..=table.right).take(1000).map(name).collect()
    }

    /// Opens the dialog that takes repeated rows out of the table around the
    /// selection.
    pub fn open_repeats(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let at = self.sel.active;
        let (table, header) = match self.book.table_of(self.sheet, at) {
            Some(t) => {
                let mut r = Rect::from(t.data());
                r.top -= u32::from(t.header);
                (r, t.header)
            }
            None => self.book.table_at(self.sheet, self.rect()),
        };
        if table.rows() < 2 {
            self.message = Some("Select the rows to compare first".into());
            return self.done(cx);
        }
        let mut form = Repeats {
            table,
            names: Vec::new(),
            from: 0,
            gone: Vec::new(),
            stay: 0,
        };
        let mut controls = vec![Control::Check(header), Control::Check(false)];
        let cols = (table.left..=table.right).take(1000);
        controls.extend(cols.map(|_| Control::Check(true)));
        form.look(self, &controls);
        self.open_form(form, controls, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(row: u32, col: u32) -> CellRef {
        CellRef { row, col }
    }

    fn book(text: &str) -> (Book, Rect) {
        let mut b = Book::new();
        let r = b.paste_text(0, text, Rect::cell(at(0, 0))).unwrap();
        (b, r)
    }

    fn texts(b: &Book, r: Rect) -> Vec<String> {
        let row = |row| {
            let cells = (r.left..=r.right).map(|col| b.shown(0, at(row, col)).text);
            cells
                .map(Option::unwrap_or_default)
                .collect::<Vec<_>>()
                .join("|")
        };
        (r.top..=r.bottom).map(row).collect()
    }

    fn all(cols: &[u32]) -> Alike {
        Alike {
            cols: cols.to_vec(),
            spaces_too: false,
        }
    }

    #[test]
    fn repeated_rows_go_and_the_others_move_up() {
        let (mut b, r) = book("चिया\t1\nTea\t2\nचिया\t1\ntea\t2\nचिया\t3\nTea \t2\n");
        assert_eq!(b.repeats(0, r, &all(&[0, 1])), [2, 3]);
        assert_eq!(b.repeats(0, r, &all(&[0])), [2, 3, 4]);
        let spaces = Alike {
            spaces_too: true,
            ..all(&[0, 1])
        };
        assert_eq!(b.repeats(0, r, &spaces), [2, 3, 5]);
        b.remove_rows_of(0, r, &[2, 3]).unwrap();
        assert_eq!(
            texts(&b, r),
            ["चिया|1", "Tea|2", "चिया|3", "Tea |2", "|", "|"]
        );
        assert!(b.undo());
        assert_eq!(texts(&b, r)[2], "चिया|1");
    }

    #[test]
    fn hidden_and_empty_rows_stay() {
        let (mut b, r) = book("a\n\na\n\na\nb\n");
        b.set_hidden(0, ed_model::sheet_ops::Axis::Rows, 2, 2, true)
            .unwrap();
        assert_eq!(b.repeats(0, r, &all(&[0])), [4]);
        b.remove_rows_of(0, r, &[4]).unwrap();
        assert_eq!(texts(&b, r), ["a", "", "a", "", "b", ""]);
    }

    #[test]
    fn a_table_gets_shorter_and_keeps_its_total() {
        let (mut b, r) = book("Item\tCount\na\t1\nb\t2\na\t1\nc\t4\n");
        b.create_table(0, r, true, None).unwrap();
        let id = b.sheet(0).unwrap().tables[0].id;
        b.show_totals(0, id, true).unwrap();
        let data = Rect::from(b.sheet(0).unwrap().tables[0].data());
        let gone = b.repeats(0, data, &all(&[0, 1]));
        b.remove_rows_of(0, data, &gone).unwrap();
        let t = &b.sheet(0).unwrap().tables[0];
        assert_eq!((t.range.bottom, t.totals), (4, true));
        let shown = texts(&b, Rect { bottom: 5, ..r });
        assert_eq!(shown, ["Item|Count", "a|1", "b|2", "c|4", "Total|7", "|"]);
    }

    #[test]
    fn many_rows_take_no_time() {
        let text: String = (0..100_000)
            .map(|i| format!("{}\t{}\n", i % 5000, i % 3))
            .collect();
        let (mut b, r) = book(&text);
        let gone = b.repeats(0, r, &all(&[0, 1]));
        assert_eq!(gone.len(), 100_000 - 15_000);
        b.remove_rows_of(0, r, &gone).unwrap();
        assert_eq!(b.sheet(0).unwrap().cells.len(), 30_000);
    }
}
