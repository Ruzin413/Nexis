//! Consolidate: puts the numbers of several areas together into one, by their
//! place or by the labels beside and above them.

use std::collections::HashMap;

use ed_model::sheet::{CellRef, CellValue};
use gpui::{Context, SharedString};

use crate::book::{Book, BookError};
use crate::entry::Entry;
use crate::form::{Control, Dialog, Row, checked, choice, chosen, text};
use crate::nav::{Rect, cell_name, has_content};
use crate::view::{SheetView, short_message};

/// What becomes of the numbers that belong together, as in Excel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Together {
    Sum,
    Count,
    Average,
    Largest,
    Smallest,
    Product,
    CountNumbers,
    StdDev,
    StdDevP,
    Var,
    VarP,
}

const WAYS: [(Together, &str, &str); 11] = [
    (Together::Sum, "Sum", "SUM"),
    (Together::Count, "Count", "COUNTA"),
    (Together::Average, "Average", "AVERAGE"),
    (Together::Largest, "Largest", "MAX"),
    (Together::Smallest, "Smallest", "MIN"),
    (Together::Product, "Product", "PRODUCT"),
    (Together::CountNumbers, "Count of numbers", "COUNT"),
    (Together::StdDev, "Standard deviation", "STDEV"),
    (Together::StdDevP, "Standard deviation of all", "STDEVP"),
    (Together::Var, "Variance", "VAR"),
    (Together::VarP, "Variance of all", "VARP"),
];

/// An area of a sheet.
pub(crate) type Source = (usize, Rect);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct How {
    pub way: Together,
    /// Rows and columns with the same label belong together.
    pub top: bool,
    pub left: bool,
    /// Formulas instead of numbers, which follow the areas.
    pub linked: bool,
}

/// The rows or columns of the result, by label or by place.
#[derive(Default)]
struct Lines {
    names: Vec<CellValue>,
    places: HashMap<String, u32>,
}

impl Lines {
    /// The line of the result for a label.
    fn named(&mut self, label: CellValue) -> Option<u32> {
        let key = match &label {
            CellValue::Text(t) if t.trim().is_empty() => return None,
            CellValue::Text(t) => t.trim().to_lowercase(),
            CellValue::Number(n) => n.to_string(),
            CellValue::Bool(b) => b.to_string(),
            _ => return None,
        };
        let next = self.names.len() as u32;
        let at = *self.places.entry(key).or_insert(next);
        if at == next {
            self.names.push(label);
        }
        Some(at)
    }
}

/// `name` as formulas write it.
pub(crate) fn sheet_cells(book: &Book, sheet: usize, r: Rect) -> String {
    let name = book.sheet(sheet).map_or("", |s| s.name.as_str());
    let name = name.replace('\'', "''");
    format!("'{name}'!{}", r.name())
}

impl Book {
    /// Puts `sources` together from the cell `to` on, as one undo step.
    pub(crate) fn consolidate(
        &mut self,
        (sheet, to): (usize, CellRef),
        sources: &[Source],
        how: How,
    ) -> Result<Rect, BookError> {
        let (mut rows, mut cols) = (Lines::default(), Lines::default());
        let (mut deep, mut wide) = (0, 0);
        // The cells that belong to each cell of the result, in order.
        let mut found: HashMap<(u32, u32), Vec<Source>> = HashMap::new();
        for &(from, r) in sources {
            let inner = Rect {
                top: r.top + u32::from(how.top),
                left: r.left + u32::from(how.left),
                ..r
            };
            let last = self.sheet(from).map(|s| crate::nav::last_cell(&s.cells));
            let last = last.unwrap_or_default();
            let inner = Rect {
                bottom: inner.bottom.min(last.row),
                right: inner.right.min(last.col),
                ..inner
            };
            if inner.top > inner.bottom || inner.left > inner.right {
                continue;
            }
            let mut line = |lines: &mut Lines, at: CellRef, place: u32, by_name: bool| match by_name
            {
                true => lines.named(self.value_at(from, at).into_owned()),
                false => Some(place),
            };
            let down: Vec<_> = (inner.top..=inner.bottom)
                .map(|row| {
                    let label = CellRef { row, col: r.left };
                    line(&mut rows, label, row - inner.top, how.left)
                })
                .collect();
            let across: Vec<_> = (inner.left..=inner.right)
                .map(|col| {
                    let label = CellRef { row: r.top, col };
                    line(&mut cols, label, col - inner.left, how.top)
                })
                .collect();
            deep = deep.max(down.iter().flatten().max().map_or(0, |n| n + 1));
            wide = wide.max(across.iter().flatten().max().map_or(0, |n| n + 1));
            for (at, _) in self.cells_in(from, inner).filter(|(_, c)| has_content(c)) {
                let place = (
                    down[(at.row - inner.top) as usize],
                    across[(at.col - inner.left) as usize],
                );
                if let (Some(row), Some(col)) = place {
                    found
                        .entry((row, col))
                        .or_default()
                        .push((from, Rect::cell(*at)));
                }
            }
        }
        if found.is_empty() {
            return Err(BookError::Refused(
                "These cells have nothing to put together",
            ));
        }
        let first = CellRef {
            row: to.row + u32::from(how.top),
            col: to.col + u32::from(how.left),
        };
        let area = Rect {
            top: to.row,
            left: to.col,
            bottom: first.row + deep - 1,
            right: first.col + wide - 1,
        };
        if area.bottom >= ed_formula::MAX_ROWS || area.right >= ed_formula::MAX_COLS {
            return Err(BookError::Refused("The result does not fit on the sheet"));
        }
        if sources
            .iter()
            .any(|(s, r)| *s == sheet && r.intersects(&area))
        {
            return Err(BookError::Refused(
                "The result would cover the cells it is made from. Choose another place",
            ));
        }
        let value = |value| Entry::Value {
            value,
            format: None,
        };
        let mut entries = Vec::new();
        for (n, name) in rows.names.into_iter().enumerate() {
            let row = first.row + n as u32;
            entries.push((CellRef { row, col: to.col }, value(name)));
        }
        for (n, name) in cols.names.into_iter().enumerate() {
            let col = first.col + n as u32;
            entries.push((CellRef { row: to.row, col }, value(name)));
        }
        let mut looks: HashMap<String, Vec<Rect>> = HashMap::new();
        for ((row, col), cells) in &found {
            let at = CellRef {
                row: first.row + row,
                col: first.col + col,
            };
            let entry = match how.linked {
                true => self.linked(sheet, cells, how.way),
                false => self
                    .together(cells, how.way)
                    .map(|v| value(CellValue::Number(v))),
            };
            let Some(entry) = entry else { continue };
            let (from, r) = cells[0];
            let code = &self.cell_style(from, r.top_left()).number_format;
            let counts = matches!(how.way, Together::Count | Together::CountNumbers);
            if !crate::format::is_general(code) && !counts {
                looks.entry(code.clone()).or_default().push(Rect::cell(at));
            }
            entries.push((at, entry));
        }
        entries.sort_by_key(|(at, _)| *at);
        const LABEL: &str = "Consolidate";
        self.as_one(LABEL, |book| {
            book.enter_all(sheet, LABEL, entries)?;
            for (code, cells) in looks {
                book.format_ranges(sheet, &cells, LABEL, |s| s.number_format.clone_from(&code))?;
            }
            Ok(area)
        })
    }

    fn together(&self, cells: &[Source], way: Together) -> Option<f64> {
        let mut numbers = Vec::with_capacity(cells.len());
        for (sheet, r) in cells {
            if let CellValue::Number(n) = *self.value_at(*sheet, r.top_left()) {
                numbers.push(n);
            }
        }
        if way == Together::Count {
            return Some(cells.len() as f64);
        }
        let count = numbers.len() as f64;
        if way == Together::CountNumbers {
            return Some(count).filter(|n| *n > 0.0);
        }
        if numbers.is_empty() {
            return None;
        }
        let sum: f64 = numbers.iter().sum();
        let mean = sum / count;
        let apart: f64 = numbers.iter().map(|n| (n - mean) * (n - mean)).sum();
        // One number alone has no deviation among samples.
        let sample = || (count > 1.0).then(|| apart / (count - 1.0));
        match way {
            Together::Sum | Together::Count | Together::CountNumbers => Some(sum),
            Together::Average => Some(mean),
            Together::Largest => numbers.into_iter().reduce(f64::max),
            Together::Smallest => numbers.into_iter().reduce(f64::min),
            Together::Product => Some(numbers.iter().product()),
            Together::StdDev => sample().map(f64::sqrt),
            Together::StdDevP => Some((apart / count).sqrt()),
            Together::Var => sample(),
            Together::VarP => Some(apart / count),
        }
    }

    /// A formula over the cells that belong together.
    fn linked(&self, sheet: usize, cells: &[Source], way: Together) -> Option<Entry> {
        self.together(cells, way)?;
        let function = WAYS.iter().find(|w| w.0 == way)?.2;
        let names = cells.iter().map(|(from, r)| match *from == sheet {
            true => cell_name(r.top_left()),
            false => sheet_cells(self, *from, *r),
        });
        // A function takes 255 parts, so many cells go in groups.
        let names: Vec<String> = names.collect();
        let args = match names.len() {
            ..=255 => names.join(","),
            _ => {
                let groups = names.chunks(255).map(|c| format!("({})", c.join(",")));
                groups.collect::<Vec<_>>().join(",")
            }
        };
        let expr = ed_formula::parse(&format!("={function}({args})")).ok()?;
        Some(Entry::Formula(expr.to_formula()))
    }

    /// Whether the first row and the first column of an area look like labels.
    fn labels_of(&self, (sheet, r): Source) -> (bool, bool) {
        let text = |row, col| {
            let v = self.value_at(sheet, CellRef { row, col });
            matches!(*v, CellValue::Text(_))
        };
        let top = r.right > r.left
            && r.bottom > r.top
            && (r.left + 1..=r.right.min(r.left + 50)).all(|c| text(r.top, c));
        let left = r.bottom > r.top
            && r.right > r.left
            && (r.top + 1..=r.bottom.min(r.top + 50)).all(|row| text(row, r.left));
        (top, left)
    }
}

const WAY: usize = 0;
const AREA: usize = 1;
const TOP: usize = 2;
const LEFT: usize = 3;
const LINKED: usize = 4;
const TO: usize = 5;

/// What [`Dialog::press`] gets for the buttons; lower numbers take an area out.
const ADD: usize = 10_000;
const EVERY_SHEET: usize = ADD + 1;

struct Consolidate {
    /// The sheet for the result.
    sheet: usize,
    sources: Vec<Source>,
    names: Vec<SharedString>,
}

impl Consolidate {
    /// Takes the area in the box, unless it is there already.
    fn add(&mut self, view: &SheetView, controls: &mut [Control], cx: &gpui::App) -> bool {
        let named = text(controls, AREA, cx);
        let Some((sheet, mut r)) = view.book.cells_named(view.sheet, &named) else {
            return false;
        };
        // Whole rows and columns end where the content does.
        let last = view
            .book
            .sheet(sheet)
            .map(|s| crate::nav::last_cell(&s.cells));
        let last = last.unwrap_or_default();
        r.bottom = r.bottom.min(last.row.max(r.top));
        r.right = r.right.min(last.col.max(r.left));
        if self.sources.contains(&(sheet, r)) {
            return true;
        }
        if self.sources.is_empty() {
            let (top, left) = view.book.labels_of((sheet, r));
            controls[TOP] = Control::Check(top);
            controls[LEFT] = Control::Check(left);
        }
        self.sources.push((sheet, r));
        let name = sheet_cells(&view.book, sheet, r)
            .replace("''", "\u{0}")
            .replace('\'', "");
        self.names.push(name.replace('\u{0}', "'").into());
        true
    }
}

impl Dialog for Consolidate {
    fn title(&self) -> SharedString {
        "Put several areas together".into()
    }

    fn confirm(&self) -> &'static str {
        "Consolidate"
    }

    fn beside(&self) -> bool {
        true
    }

    fn ranges(&self) -> &'static [usize] {
        &[AREA, TO]
    }

    fn first(&self) -> usize {
        0
    }

    fn rows(&self, _controls: &[Control]) -> Vec<Row> {
        let mut rows = vec![Row::new("Work out", [WAY])];
        for (i, name) in self.names.iter().enumerate() {
            rows.push(Row {
                remove: Some(i),
                ..Row::new(name.clone(), [])
            });
        }
        rows.push(Row {
            buttons: vec![("Add", ADD)],
            ..Row::new("Cells to add", [AREA])
        });
        if self.sources.len() == 1 {
            rows.push(Row {
                buttons: vec![("Add the same cells of every sheet", EVERY_SHEET)],
                ..Row::new("", [])
            });
        }
        rows.push(Row::new("The top row has labels", [TOP]));
        rows.push(Row::new("The left column has labels", [LEFT]));
        rows.push(Row::new("Follow later changes (formulas)", [LINKED]));
        rows.push(Row::new("Put it from", [TO]));
        rows
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        controls: &mut Vec<Control>,
        which: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        match which {
            ADD => {
                if self.add(view, controls, cx)
                    && let Some(Control::Text(f)) = controls.get(AREA)
                {
                    f.update(cx, |f, cx| f.set_text("", cx));
                }
            }
            EVERY_SHEET => {
                if let Some(&(first, r)) = self.sources.first() {
                    let sheets =
                        (0..view.book.sheet_count()).filter(|s| *s != first && *s != self.sheet);
                    for s in sheets {
                        let used = view.book.cells_in(s, r).any(|(_, c)| has_content(c));
                        if used && !self.sources.contains(&(s, r)) {
                            self.sources.push((s, r));
                            let name = view.book.sheet(s).map_or("", |s| s.name.as_str());
                            self.names.push(format!("{name}!{}", r.name()).into());
                        }
                    }
                }
            }
            i if i < self.sources.len() => {
                self.sources.remove(i);
                self.names.remove(i);
            }
            _ => {}
        }
        false
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let mut sources = self.sources.clone();
        // An area still in the box counts as well.
        let named = text(controls, AREA, cx);
        if let Some(more) = view.book.cells_named(view.sheet, &named)
            && !sources.contains(&more)
        {
            sources.push(more);
        } else if !named.trim().is_empty() && view.book.cells_named(view.sheet, &named).is_none() {
            return Err(format!("{named} is no area of cells"));
        }
        if sources.is_empty() {
            return Err("Select the first area and press Add".into());
        }
        let to = view.book.cells_named(self.sheet, &text(controls, TO, cx));
        let (sheet, to) = to.ok_or("Enter the first cell for the result, such as A1")?;
        let how = How {
            way: WAYS[chosen(controls, WAY).min(WAYS.len() - 1)].0,
            top: checked(controls, TOP),
            left: checked(controls, LEFT),
            linked: checked(controls, LINKED),
        };
        let done = view.book.consolidate((sheet, to.top_left()), &sources, how);
        let area = done.map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        if sheet != view.sheet {
            view.set_sheet(sheet, cx);
        }
        view.sel.select_rect(area);
        view.scroll_to(area.top_left());
        Ok(())
    }
}

impl SheetView {
    pub fn open_consolidate(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let ways: Vec<&str> = WAYS.iter().map(|w| w.1).collect();
        let to = sheet_cells(&self.book, self.sheet, Rect::cell(self.sel.active));
        let to = match self.book.sheet_count() {
            1 => cell_name(self.sel.active),
            _ => to,
        };
        let controls = vec![
            choice(&ways, 0),
            self.new_field("", "select cells", cx),
            Control::Check(false),
            Control::Check(false),
            Control::Check(false),
            self.new_field(&to, "A1", cx),
        ];
        let form = Consolidate {
            sheet: self.sheet,
            sources: Vec::new(),
            names: Vec::new(),
        };
        self.open_form(form, controls, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOW: How = How {
        way: Together::Sum,
        top: true,
        left: true,
        linked: false,
    };

    fn at(name: &str) -> CellRef {
        Book::new().cells_named(0, name).unwrap().1.top_left()
    }

    /// Two sheets of sales with other rows and columns, and an empty one.
    fn book() -> Book {
        let mut b = Book::new();
        b.add_sheet().unwrap();
        b.add_sheet().unwrap();
        let rows: [(usize, &[[&str; 3]]); 2] = [
            (
                0,
                &[["", "Q1", "Q2"], ["चिया", "10", "20"], ["Coffee", "5", "6"]],
            ),
            (
                1,
                &[["", "Q2", "Q1"], ["coffee", "1", "2"], ["Milk", "7", ""]],
            ),
        ];
        for (sheet, rows) in rows {
            for (row, texts) in rows.iter().enumerate() {
                for (col, t) in texts.iter().enumerate() {
                    let at = CellRef {
                        row: row as u32,
                        col: col as u32,
                    };
                    b.enter(sheet, at, t).unwrap();
                }
            }
        }
        b
    }

    fn texts(b: &Book, r: Rect) -> Vec<Vec<String>> {
        let row = |row| {
            let cell = |col| b.shown(2, CellRef { row, col }).text.unwrap_or_default();
            (r.left..=r.right).map(cell).collect()
        };
        (r.top..=r.bottom).map(row).collect()
    }

    #[test]
    fn labels_say_what_belongs_together() {
        let mut b = book();
        let area = Rect::spanning(at("A1"), at("C3"));
        let sources = [(0, area), (1, area)];
        // The same as real Excel gives, in its order of first appearance.
        let expected = [
            ["", "Q1", "Q2"],
            ["चिया", "10", "20"],
            ["Coffee", "7", "7"],
            ["Milk", "", "7"],
        ];
        for linked in [false, true] {
            let how = How { linked, ..HOW };
            let r = b.consolidate((2, at("A1")), &sources, how).unwrap();
            assert_eq!(r.name(), "A1:C4");
            assert_eq!(texts(&b, r), expected);
            let formula = b.cell(2, at("B3")).unwrap().formula.clone();
            assert_eq!(
                formula.as_deref(),
                linked.then_some("SUM(Sheet1!B3,Sheet2!C2)")
            );
            assert!(b.undo());
            assert!(b.sheet(2).unwrap().cells.is_empty());
        }
    }

    #[test]
    fn places_belong_together_without_labels() {
        let mut b = book();
        let area = Rect::spanning(at("B2"), at("C3"));
        let sources = [(0, area), (1, area)];
        let how = |way| How {
            way,
            top: false,
            left: false,
            linked: false,
        };
        let mut result = |way| {
            let r = b.consolidate((2, at("B2")), &sources, how(way)).unwrap();
            let t = texts(&b, r);
            b.undo();
            t
        };
        assert_eq!(result(Together::Sum), [["11", "22"], ["12", "6"]]);
        assert_eq!(result(Together::Average), [["5.5", "11"], ["6", "6"]]);
        assert_eq!(result(Together::CountNumbers), [["2", "2"], ["2", "1"]]);
        assert_eq!(result(Together::Largest)[0], ["10", "20"]);
        // VAR(10, 1) and VARP(10, 1) in Excel.
        assert_eq!(result(Together::Var)[0][0], "40.5");
        assert_eq!(result(Together::VarP)[0][0], "20.25");
        // One number has no variance among samples.
        assert_eq!(result(Together::Var)[1][1], "");
    }

    #[test]
    fn the_result_does_not_cover_its_sources() {
        let mut b = book();
        let area = Rect::spanning(at("A1"), at("C3"));
        assert!(b.consolidate((0, at("B2")), &[(0, area)], HOW).is_err());
        assert!(b.consolidate((0, at("E1")), &[(2, area)], HOW).is_err());
        assert_eq!(b.labels_of((0, area)), (true, true));
    }
}
