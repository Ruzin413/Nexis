//! Subtotal: a line with totals after every group of rows with the same
//! value, and one for all of them.

use std::cmp::Ordering;

use ed_model::history::Transaction;
use ed_model::sheet::{
    Cell, CellRef, CellValue, LineGroup, Lines, MAX_LEVEL, PartKind, SheetPart, Style, StyleId,
};
use ed_model::sheet_ops::{Axis, MAX_ROWS, SheetOp, inserted_rows};
use gpui::{Context, SharedString};

use crate::book::{Book, BookError, Tracked, rewrite_formula, style_id};
use crate::form::{Control, Dialog, Row, checked, choice, chosen};
use crate::nav::{Rect, cell_name, has_content};
use crate::sort::{SortKey, compare_values};
use crate::view::{SheetView, short_message};

/// Names of what totals are worked out with, the numbers SUBTOTAL has for
/// them and the words in their lines, as Excel writes them.
const KINDS: [(&str, u8, &str); 8] = [
    ("Sum", 9, "Total"),
    ("Count", 3, "Count"),
    ("Average", 1, "Average"),
    ("Largest", 4, "Max"),
    ("Smallest", 5, "Min"),
    ("Product", 6, "Product"),
    ("Count of numbers", 2, "Count"),
    ("Standard deviation", 7, "StdDev"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subtotals {
    /// The column whose changes begin a new group.
    pub by: u32,
    /// The columns that get totals.
    pub cols: Vec<u32>,
    /// The number of the function, as SUBTOTAL has it.
    pub function: u8,
    /// Sorts by `by` first, so that equal values stand together.
    pub sort: bool,
    /// Takes away the totals that are there.
    pub replace: bool,
    /// Every group is printed on a page of its own.
    pub breaks: bool,
    /// The totals stand below their groups, not above.
    pub below: bool,
}

type Tx<'a> = Transaction<'a, Tracked>;

/// Whether a formula is a total of this kind.
fn is_total(c: &Cell) -> bool {
    let start = c.formula.as_deref().and_then(|f| f.get(..9));
    start.is_some_and(|f| f.eq_ignore_ascii_case("SUBTOTAL("))
}

/// The rows of `r` with totals, in order.
fn total_rows(tx: &Tx<'_>, sheet: usize, r: Rect) -> Vec<u32> {
    let cells = &tx.doc().wb.sheets[sheet].cells;
    let from = CellRef { row: r.top, col: 0 };
    let to = CellRef {
        row: r.bottom,
        col: u32::MAX,
    };
    let inside = cells.range(from..=to);
    let mut rows: Vec<u32> = inside
        .filter(|(at, c)| r.contains(**at) && is_total(c))
        .map(|(at, _)| at.row)
        .collect();
    rows.dedup();
    rows
}

/// Takes the lines with totals out of `r`, and the groups they made. Returns
/// what is left of `r`.
fn remove(tx: &mut Tx<'_>, sheet: usize, mut r: Rect) -> Result<Rect, BookError> {
    let rows = total_rows(tx, sheet, r);
    if rows.is_empty() {
        return Ok(r);
    }
    show_all(tx, sheet, r)?;
    let mut outline = tx.doc().wb.sheets[sheet].outline.clone();
    outline.rows.levels.set(r.top, r.bottom, None);
    outline.rows.folded.set(r.top, r.bottom + 1, None);
    let part = SheetPart::Outline(Box::new(outline));
    tx.apply(&SheetOp::SetPart { sheet, part })?;
    // Lines that stand together go together.
    let mut end = rows.len();
    while end > 0 {
        let mut start = end - 1;
        while start > 0 && rows[start - 1] + 1 == rows[start] {
            start -= 1;
        }
        let (at, count) = (rows[start], (end - start) as u32);
        let op = SheetOp::delete(sheet, Axis::Rows, at, count);
        tx.apply(&op.rewriting(rewrite_formula))?;
        end = start;
    }
    r.bottom -= (rows.len() as u32).min(r.rows() - 1);
    Ok(r)
}

/// Opens the groups in `r`.
fn show_all(tx: &mut Tx<'_>, sheet: usize, r: Rect) -> Result<(), BookError> {
    let s = &tx.doc().wb.sheets[sheet];
    let inside = |g: &LineGroup| g.first >= r.top && g.last <= r.bottom;
    let groups = s.outline.rows.groups().into_iter().flatten();
    let folded: Vec<_> = groups
        .filter(|g| inside(g) && s.is_folded(Axis::Rows, *g))
        .collect();
    let mut hidden: Lines = s.hidden_rows.clone();
    for g in folded {
        hidden.set(g.first, g.last, None);
    }
    if hidden != s.hidden_rows {
        let part = SheetPart::HiddenRows(hidden);
        tx.apply(&SheetOp::SetPart { sheet, part })?;
    }
    Ok(())
}

/// One empty row at `at`, looking like the one above.
fn insert_row(tx: &mut Tx<'_>, sheet: usize, at: u32) -> Result<(), BookError> {
    let cells = inserted_rows(&tx.doc().wb, sheet, at, 1, rewrite_formula);
    let mut op = SheetOp::insert(sheet, Axis::Rows, at, 1).rewriting(rewrite_formula);
    if let SheetOp::Insert { cells: new, .. } = &mut op {
        *new = cells;
    }
    Ok(tx.apply(&op)?)
}

struct Line {
    row: u32,
    label: String,
    first: u32,
    last: u32,
}

impl Book {
    /// Puts totals into the rows of `data`, which has no header. Returns how
    /// many groups there are.
    pub fn subtotals(
        &mut self,
        sheet: usize,
        data: Rect,
        how: &Subtotals,
    ) -> Result<usize, BookError> {
        let refused = BookError::Refused;
        let word = KINDS.iter().find(|k| k.1 == how.function);
        let Some(&(_, function, word)) = word.filter(|_| !how.cols.is_empty()) else {
            return Err(refused("Tick at least one column to work out"));
        };
        if self.table_of(sheet, data.top_left()).is_some() {
            return Err(refused(
                "A table has its totals in one row. Turn it into plain cells first, with “Convert to Range”",
            ));
        }
        if self.merges_in(sheet, data).next().is_some() {
            return Err(refused("Unmerge the cells of these rows first"));
        }
        if self.pivot_of(sheet, data.top_left()).is_some() {
            return Err(refused("A pivot table has subtotals of its own"));
        }
        let label = "Subtotal";
        let before = self.steps();
        let done = self.add_subtotals(sheet, data, how, (function, word));
        match done.is_ok() {
            true => self.join_steps(before, label),
            false => while self.steps() > before && self.undo() {},
        }
        done
    }

    fn add_subtotals(
        &mut self,
        sheet: usize,
        data: Rect,
        how: &Subtotals,
        words: (u8, &str),
    ) -> Result<usize, BookError> {
        let (data, nested) = self.transact("Subtotal", |tx| {
            let data = match how.replace {
                true => remove(tx, sheet, data)?,
                false => data,
            };
            Ok((data, !total_rows(tx, sheet, data).is_empty()))
        })?;
        if how.sort && !nested {
            let key = SortKey {
                col: how.by,
                descending: false,
            };
            self.sort(sheet, data, &[key], false)?;
        }
        self.transact("Subtotal", |tx| add(tx, sheet, data, how, words, nested))
    }

    /// Takes the lines with totals out of `r` again.
    pub fn remove_subtotals(&mut self, sheet: usize, r: Rect) -> Result<(), BookError> {
        self.transact("Remove subtotals", |tx| {
            if total_rows(tx, sheet, r).is_empty() {
                return Err(BookError::Refused("There are no subtotals here"));
            }
            remove(tx, sheet, r).map(|_| ())
        })
    }
}

fn add(
    tx: &mut Tx<'_>,
    sheet: usize,
    data: Rect,
    how: &Subtotals,
    (function, word): (u8, &str),
    nested: bool,
) -> Result<usize, BookError> {
    let refused = BookError::Refused;
    let old = total_rows(tx, sheet, data);
    let s = &tx.doc().wb.sheets[sheet];
    let value = |row| {
        let cell = s.cells.get(&CellRef { row, col: how.by });
        cell.map_or(&CellValue::Empty, |c| &c.value)
    };
    // The groups: rows with the same value, up to the next total.
    let mut groups: Vec<(u32, u32)> = Vec::new();
    for row in data.top..=data.bottom {
        if old.binary_search(&row).is_ok() {
            continue;
        }
        match groups.last_mut() {
            Some(g)
                if g.1 + 1 == row && compare_values(value(g.1), value(row)) == Ordering::Equal =>
            {
                g.1 = row;
            }
            _ => groups.push((row, row)),
        }
    }
    let more = groups.len() as u32 + u32::from(!nested);
    let used = s.cells.last_key_value().map_or(0, |(at, _)| at.row);
    if used + more >= MAX_ROWS {
        return Err(refused("There is no room for the totals on this sheet"));
    }
    if (data.top..=data.bottom).any(|r| s.outline.rows.level(r) + 2 > MAX_LEVEL) {
        return Err(refused("Groups can be seven deep"));
    }
    let date1904 = tx.doc().wb.date1904;
    let labels: Vec<String> = groups
        .iter()
        .map(|g| {
            let format = style_of(tx, sheet, g.0, how.by).number_format;
            let shown = crate::format::show(value(g.0), &format, date1904);
            shown.text.unwrap_or_default()
        })
        .collect();
    let levels: Vec<u8> = groups.iter().map(|g| s.outline.rows.level(g.0)).collect();

    // From the last one up, so that the others stay where they are.
    if !nested {
        let at = if how.below { data.bottom + 1 } else { data.top };
        if how.below {
            insert_row(tx, sheet, at)?;
        }
    }
    for g in groups.iter().rev() {
        insert_row(tx, sheet, if how.below { g.1 + 1 } else { g.0 })?;
    }
    if !nested && !how.below {
        insert_row(tx, sheet, data.top)?;
    }
    let on_top = u32::from(!nested && !how.below);
    let mut lines: Vec<Line> = Vec::with_capacity(groups.len() + 1);
    for (i, (g, label)) in groups.iter().zip(labels).enumerate() {
        let moved = i as u32 + on_top;
        let (row, first) = match how.below {
            true => (g.1 + 1 + moved, g.0 + moved),
            false => (g.0 + moved, g.0 + moved + 1),
        };
        let last = first + (g.1 - g.0);
        lines.push(Line {
            row,
            label: format!("{label} {word}").trim_start().to_owned(),
            first,
            last,
        });
    }
    let end = data.bottom + groups.len() as u32 + on_top;
    if !nested {
        let (row, first, last) = match how.below {
            true => (end + 1, data.top, end),
            false => (data.top, data.top + 1, end),
        };
        lines.push(Line {
            row,
            label: format!("Grand {word}"),
            first,
            last,
        });
    }
    write(tx, sheet, how, function, &lines)?;

    let mut outline = tx.doc().wb.sheets[sheet].outline.clone();
    outline.rows.after = how.below;
    for (line, level) in lines.iter().zip(&levels) {
        let own = if nested { (*level).max(1) } else { level + 1 };
        let rows = &mut outline.rows.levels;
        rows.set(line.first, line.last, Some(own + 1));
        rows.set(line.row, line.row, Some(own));
    }
    let part = SheetPart::Outline(Box::new(outline));
    tx.apply(&SheetOp::SetPart { sheet, part })?;
    if how.breaks {
        let part = tx.doc().wb.sheets[sheet].part(PartKind::PageSetup);
        if let SheetPart::PageSetup(mut page) = part {
            // A break stands above its row.
            let groups = &lines[..groups.len()];
            let starts = groups[1..].iter().map(|l| l.first.min(l.row));
            page.row_breaks.extend(starts);
            let part = SheetPart::PageSetup(page);
            tx.apply(&SheetOp::SetPart { sheet, part })?;
        }
    }
    Ok(groups.len())
}

fn style_of(tx: &Tx<'_>, sheet: usize, row: u32, col: u32) -> Style {
    let wb = &tx.doc().wb;
    let at = CellRef { row, col };
    let s = &wb.sheets[sheet];
    let id = s.cells.get(&at).map_or_else(|| s.style_at(at), |c| c.style);
    wb.styles.get(id.0 as usize).cloned().unwrap_or_default()
}

fn write(
    tx: &mut Tx<'_>,
    sheet: usize,
    how: &Subtotals,
    function: u8,
    lines: &[Line],
) -> Result<(), BookError> {
    // The bold twin of each style that comes up.
    let mut bold: Vec<(StyleId, StyleId)> = Vec::new();
    for line in lines {
        let cols = how.cols.iter().filter(|c| **c != how.by);
        // The name stands left of its totals when both want one column.
        let name = match how.cols.contains(&how.by) {
            true => how.by.checked_sub(1),
            false => Some(how.by),
        };
        let own = how.cols.contains(&how.by).then_some(&how.by);
        let mut put: Vec<(u32, Option<String>)> = Vec::new();
        put.extend(name.map(|col| (col, None)));
        for &col in cols.chain(own) {
            let cell = |row| cell_name(CellRef { row, col });
            let (a, b) = (cell(line.first), cell(line.last));
            put.push((col, Some(format!("SUBTOTAL({function},{a}:{b})"))));
        }
        for (col, formula) in put {
            let like = match line.row == line.first.saturating_sub(1) {
                true => line.first,
                false => line.last,
            };
            let at = CellRef { row: like, col };
            let s = &tx.doc().wb.sheets[sheet];
            let id = s.cells.get(&at).map_or_else(|| s.style_at(at), |c| c.style);
            let known = bold.iter().find(|b| b.0 == id).map(|b| b.1);
            let style = match known {
                Some(style) => style,
                None => {
                    let style = Style {
                        bold: true,
                        ..style_of(tx, sheet, like, col)
                    };
                    let new = style_id(tx, &style)?;
                    bold.push((id, new));
                    new
                }
            };
            let value = match formula {
                Some(_) => CellValue::Empty,
                None => CellValue::Text(line.label.clone()),
            };
            let at = CellRef { row: line.row, col };
            let cell = Cell {
                value,
                formula,
                style,
                ..Cell::default()
            };
            tx.apply(&SheetOp::set_cell(sheet, at, cell))?;
        }
    }
    Ok(())
}

/// Columns the dialog shows at once.
const SHOWN: usize = 10;
const BY: usize = 0;
const KIND: usize = 1;
const SORT: usize = 2;
const REPLACE: usize = 3;
const BREAKS: usize = 4;
const BELOW: usize = 5;
const FIRST: usize = 6;

const REMOVE: usize = 0;
const BACK: usize = 1;
const ON: usize = 2;

struct Form {
    data: Rect,
    names: Vec<SharedString>,
    from: usize,
    has_totals: bool,
}

impl Dialog for Form {
    fn title(&self) -> SharedString {
        "Subtotal".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        let mut rows = vec![
            Row::new("For each", [BY]),
            Row::new("Work out", [KIND]),
            Row::new("Of these columns:", []),
        ];
        let names = self.names.iter().enumerate();
        let names = names.skip(self.from).take(SHOWN);
        rows.extend(names.map(|(i, name)| Row::new(name.clone(), [FIRST + i])));
        rows.push(Row::new("Sort by it first", [SORT]));
        if self.has_totals {
            rows.push(Row::new("Replace the subtotals that are there", [REPLACE]));
        }
        rows.push(Row::new("Print each group on its own page", [BREAKS]));
        rows.push(Row::new("Totals below the rows", [BELOW]));
        rows
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        let mut out = Vec::new();
        if self.has_totals {
            out.push(("Remove All", REMOVE));
        }
        if self.from > 0 {
            out.push(("Previous", BACK));
        }
        if self.from + SHOWN < self.names.len() {
            out.push(("Next", ON));
        }
        out
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        _: &mut Vec<Control>,
        which: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        match which {
            BACK => self.from = self.from.saturating_sub(SHOWN),
            ON => self.from += SHOWN,
            _ => {
                let done = view.book.remove_subtotals(view.sheet, self.data);
                view.after_book_change(cx);
                view.message = done.err().map(|e| short_message(&e));
                return true;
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
        let cols = self.data.left..=self.data.right;
        let how = Subtotals {
            by: self.data.left + chosen(controls, BY) as u32,
            cols: cols
                .zip(FIRST..controls.len())
                .filter(|(_, i)| checked(controls, *i))
                .map(|(col, _)| col)
                .collect(),
            function: KINDS[chosen(controls, KIND).min(KINDS.len() - 1)].1,
            sort: checked(controls, SORT),
            replace: checked(controls, REPLACE),
            breaks: checked(controls, BREAKS),
            below: checked(controls, BELOW),
        };
        let done = view.book.subtotals(view.sheet, self.data, &how);
        let groups = done.map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        view.say_done(match groups {
            1 => "1 subtotal added".to_owned(),
            n => format!("{n} subtotals added"),
        });
        Ok(())
    }
}

impl SheetView {
    /// Opens the dialog that adds totals to the list around the selection.
    pub fn open_subtotals(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let (table, header) = self.book.table_at(self.sheet, self.rect());
        // Totals need names for the columns: a first row of texts is taken
        // as such even when the rows below are texts too.
        let header = header || self.book.first_row_names(self.sheet, table);
        let mut data = table;
        data.top += u32::from(header);
        if data.top >= data.bottom {
            self.message = Some("Select a list with a few rows first".into());
            return self.done(cx);
        }
        let names = self.column_names(table, header);
        let numbers = |col| {
            let rows = data.top..=data.bottom.min(data.top + 50);
            let mut all = rows.map(|row| self.book.value_at(self.sheet, CellRef { row, col }));
            all.any(|v| matches!(*v, CellValue::Number(_)))
        };
        let last = data.left + names.len() as u32 - 1;
        let texts = |col: &u32| !numbers(*col);
        let active = Some(self.sel.active.col).filter(|c| (data.left..=last).contains(c));
        let by = active.filter(texts);
        let by = by.or_else(|| (data.left..=last).find(texts));
        let by = by.unwrap_or(data.left) - data.left;
        // The last column with amounts, as Excel guesses.
        let sum = (data.left..=last).rev().find(|c| numbers(*c));
        let options: Vec<&str> = names.iter().map(|n| n.as_ref()).collect();
        let kinds: Vec<&str> = KINDS.iter().map(|k| k.0).collect();
        let mut controls = vec![choice(&options, by as usize), choice(&kinds, 0)];
        controls.extend([true, true, false, true].map(Control::Check));
        controls.extend((data.left..=last).map(|c| Control::Check(Some(c) == sum)));
        let mut cells = self.book.cells_in(self.sheet, data);
        let has_totals = cells.any(|(_, c)| has_content(c) && is_total(c));
        drop(cells);
        let form = Form {
            data,
            names,
            from: 0,
            has_totals,
        };
        self.open_form(form, controls, cx);
    }
}
