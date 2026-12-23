//! Scenarios: named sets of values for some cells. One is shown by putting its
//! values into the cells; a new sheet compares what all of them give.

use std::collections::HashSet;

use ed_formula::{CellAddr, Value, number_to_text};
use ed_model::sheet::{
    CellRange, CellRef, CellValue, HAlign, MAX_SCENARIO_CELLS, Scenario, Scenarios, SheetPart,
};
use gpui::{Context, SharedString};

use crate::book::{Book, BookError};
use crate::entry::{Entry, parse_entry};
use crate::form::{Control, Dialog, Row, checked, text};
use crate::nav::{Rect, cell_name};
use crate::trace_goal::WhatIf;
use crate::view::{SheetView, short_message};

const LABEL: &str = "Scenario";
/// Results compared when none are named.
const MOST_GUESSED: usize = 10;

/// What a scenario puts into a cell.
fn value_of(text: &str) -> CellValue {
    match text.parse::<f64>() {
        Ok(n) if n.is_finite() => CellValue::Number(n),
        _ if text.is_empty() => CellValue::Empty,
        _ => CellValue::Text(text.to_owned()),
    }
}

fn text_of(value: &CellValue) -> String {
    match value {
        CellValue::Number(n) => number_to_text(*n),
        CellValue::Text(t) => t.clone(),
        CellValue::Bool(true) => "TRUE".into(),
        CellValue::Bool(false) => "FALSE".into(),
        _ => String::new(),
    }
}

fn formula_value(value: &CellValue) -> Value {
    match value {
        CellValue::Number(n) => Value::Number(*n),
        CellValue::Text(t) => Value::Text(t.clone()),
        CellValue::Bool(b) => Value::Bool(*b),
        _ => Value::Blank,
    }
}

impl Book {
    pub(crate) fn scenarios(&self, sheet: usize) -> Scenarios {
        self.sheet(sheet)
            .map(|s| s.scenarios.clone())
            .unwrap_or_default()
    }

    pub fn set_scenarios(&mut self, sheet: usize, all: Scenarios) -> Result<(), BookError> {
        self.set_part(LABEL, sheet, SheetPart::Scenarios(Box::new(all)))
    }

    /// Puts the values of a scenario into its cells, as one undo step.
    pub(crate) fn show_scenario(&mut self, sheet: usize, which: usize) -> Result<(), BookError> {
        let mut all = self.scenarios(sheet);
        let Some(s) = all.list.get(which) else {
            return Ok(());
        };
        let entry = |(at, text): &(CellRef, String)| {
            let entry = match value_of(text) {
                CellValue::Empty => Entry::Clear,
                value => Entry::Value {
                    value,
                    format: None,
                },
            };
            (*at, entry)
        };
        let entries = s.cells.iter().map(entry).collect();
        all.shown = Some(which);
        self.as_one("Show scenario", |book| {
            book.enter_all(sheet, LABEL, entries)?;
            book.set_scenarios(sheet, all)
        })
    }

    /// The text that names a cell for the reader: beside it, or above it.
    pub(crate) fn label_of(&self, sheet: usize, at: CellRef) -> Option<String> {
        let text = |at: CellRef| match &*self.value_at(sheet, at) {
            CellValue::Text(t) if !t.trim().is_empty() => Some(t.trim().to_owned()),
            _ => None,
        };
        let left = (at.col.saturating_sub(5)..at.col).rev();
        let mut left = left.map(|col| CellRef { col, ..at });
        let above = (at.row.saturating_sub(50)..at.row).rev();
        let mut above = above.map(|row| CellRef { row, ..at });
        left.find_map(text).or_else(|| above.find_map(text))
    }

    /// The last formulas that follow from the cells of the scenarios.
    pub fn guessed_results(&self, sheet: usize, all: &Scenarios) -> Vec<Rect> {
        let cells = all.list.iter().flat_map(|s| s.cells.iter().map(|c| c.0));
        let mut open: Vec<CellAddr> = cells
            .map(|at| CellAddr::new(sheet as u32, at.row, at.col))
            .collect();
        let mut seen: HashSet<CellAddr> = open.iter().copied().collect();
        let mut ends = Vec::new();
        while let Some(at) = open.pop() {
            let next = self.graph().dependents(at);
            if next.is_empty() && at.sheet == sheet as u32 {
                let place = CellRef {
                    row: at.row,
                    col: at.col,
                };
                if self.cell(sheet, place).is_some_and(|c| c.formula.is_some()) {
                    ends.push(Rect::cell(place));
                }
            }
            open.extend(next.into_iter().filter(|n| seen.insert(*n)));
            if seen.len() > 100_000 {
                break;
            }
        }
        ends.sort_by_key(|r| (r.top, r.left));
        ends.truncate(MOST_GUESSED);
        ends
    }

    /// Adds a sheet after `sheet` that shows the values and the results of
    /// each scenario side by side, and returns its place.
    pub fn compare_scenarios(
        &mut self,
        sheet: usize,
        results: &[Rect],
    ) -> Result<usize, BookError> {
        let mut all = self.scenarios(sheet);
        let mut changing: Vec<CellRef> = Vec::new();
        for (at, _) in all.list.iter().flat_map(|s| &s.cells) {
            if !changing.contains(at) {
                changing.push(*at);
            }
        }
        let results_at: Vec<CellRef> = results
            .iter()
            .flat_map(|r| {
                (r.top..=r.bottom)
                    .flat_map(|row| (r.left..=r.right).map(move |col| CellRef { row, col }))
            })
            .take(1000)
            .collect();
        if all.list.is_empty() || results_at.is_empty() {
            return Err(BookError::Refused(
                "Name the cells with the results to compare",
            ));
        }
        let inputs: Vec<(usize, CellRef)> = changing.iter().map(|at| (sheet, *at)).collect();
        let name = |at: &CellRef| match self.label_of(sheet, *at) {
            Some(label) => format!("{label} ({})", cell_name(*at)),
            None => cell_name(*at),
        };
        let now = |at: &CellRef| self.value_at(sheet, *at).into_owned();
        // The rows of the new sheet, and the cell each row is about.
        let mut rows: Vec<(Vec<CellValue>, Option<CellRef>)> = Vec::new();
        let words = |t: &str| CellValue::Text(t.to_owned());
        rows.push((vec![words("Scenario summary")], None));
        rows.push((Vec::new(), None));
        let names = all.list.iter().map(|s| words(&s.name));
        rows.push((
            [CellValue::Empty, words("Now")]
                .into_iter()
                .chain(names)
                .collect(),
            None,
        ));
        if all.list.iter().any(|s| !s.note.is_empty()) {
            let notes = all.list.iter().map(|s| words(&s.note));
            rows.push((
                [words("Note"), CellValue::Empty]
                    .into_iter()
                    .chain(notes)
                    .collect(),
                None,
            ));
        }
        rows.push((vec![words("Changing cells")], None));
        let first_values = rows.len();
        for at in &changing {
            let mut row = vec![words(&name(at)), now(at)];
            for s in &all.list {
                let own = s.cells.iter().find(|c| c.0 == *at);
                row.push(own.map_or_else(|| now(at), |c| value_of(&c.1)));
            }
            rows.push((row, Some(*at)));
        }
        rows.push((vec![words("Results")], None));
        let first_results = rows.len();
        for at in &results_at {
            let mut row = vec![words(&name(at)), now(at)];
            let what_if = WhatIf::new(self, &inputs, (sheet, *at)).ok();
            for i in 0..all.list.len() {
                let value = match &what_if {
                    None => now(at),
                    Some(w) => {
                        let values = rows[first_values..first_values + changing.len()].iter();
                        let values: Vec<Value> =
                            values.map(|r| formula_value(&r.0[i + 2])).collect();
                        crate::book::from_value(w.result(&values))
                    }
                };
                row.push(value);
            }
            rows.push((row, Some(*at)));
        }
        let wide = all.list.len() as u32 + 1;
        let mut looks: Vec<(u32, String)> = Vec::new();
        let mut entries = Vec::new();
        for (n, (row, about)) in rows.into_iter().enumerate() {
            let n = n as u32;
            if let Some(at) = about {
                let code = &self.cell_style(sheet, at).number_format;
                if !crate::format::is_general(code) {
                    looks.push((n, code.clone()));
                }
            }
            for (col, value) in row.into_iter().enumerate() {
                if value != CellValue::Empty {
                    let at = CellRef {
                        row: n,
                        col: col as u32,
                    };
                    entries.push((
                        at,
                        Entry::Value {
                            value,
                            format: None,
                        },
                    ));
                }
            }
        }
        all.results = results.iter().map(|r| CellRange::from(*r)).collect();
        let to = sheet + 1;
        let headings = [first_values as u32 - 1, first_results as u32 - 1];
        self.as_one("Compare scenarios", |book| {
            book.set_scenarios(sheet, all)?;
            book.add_sheet_at(to)?;
            let base = "Scenario summary";
            let more = (2..100).map(|n| format!("{base} {n}"));
            let mut names = std::iter::once(base.to_owned()).chain(more);
            names.any(|name| book.rename_sheet(to, &name).is_ok());
            book.enter_all(to, LABEL, entries)?;
            let line = |row: u32| Rect {
                top: row,
                left: 0,
                bottom: row,
                right: wide,
            };
            book.format_ranges(to, &[line(0)], LABEL, |s| {
                s.bold = true;
                s.font_size = Some(14.0);
            })?;
            book.format_ranges(to, &[line(2)], LABEL, |s| {
                s.bold = true;
                s.fill_color = Some(0x44_54_6a);
                s.font_color = Some(0xff_ff_ff);
            })?;
            // The names stand over their numbers.
            let names = Rect { left: 1, ..line(2) };
            book.format_ranges(to, &[names], LABEL, |s| s.h_align = HAlign::Right)?;
            book.format_ranges(to, &headings.map(line), LABEL, |s| {
                s.bold = true;
                s.fill_color = Some(0xd9_d9_d9);
            })?;
            for (row, code) in looks {
                let numbers = Rect {
                    left: 1,
                    ..line(row)
                };
                book.format_ranges(to, &[numbers], LABEL, |s| s.number_format.clone_from(&code))?;
            }
            for col in 0..=wide {
                let width = if col == 0 { 28.0 } else { 16.0 };
                book.set_col_width(to, col, Some(width))?;
            }
            Ok(to)
        })
    }
}

/// What the buttons of a scenario send: its place times this, and which.
const BUTTONS: usize = 4;
const SHOW: usize = 0;
const EDIT: usize = 1;
const REMOVE: usize = 2;
const NEW: usize = 100_000;
const COMPARE: usize = NEW + 1;

struct Manager {
    sheet: usize,
    all: Scenarios,
}

impl Dialog for Manager {
    fn title(&self) -> SharedString {
        "Scenarios".into()
    }

    fn confirm(&self) -> &'static str {
        "Close"
    }

    fn beside(&self) -> bool {
        true
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        let mut extras = vec![("New…", NEW)];
        if !self.all.list.is_empty() {
            extras.push(("Compare…", COMPARE));
        }
        extras
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        if self.all.list.is_empty() {
            let what = "Keep several sets of values for the same cells, such as a good and a bad year, and switch between them or compare their results.";
            return vec![Row::new(what, [])];
        }
        let row = |(i, s): (usize, &Scenario)| {
            let mark = if self.all.shown == Some(i) {
                "✓ "
            } else {
                ""
            };
            Row {
                buttons: vec![("Show", i * BUTTONS + SHOW), ("Edit", i * BUTTONS + EDIT)],
                remove: Some(i * BUTTONS + REMOVE),
                ..Row::new(format!("{mark}{}", s.name), [])
            }
        };
        self.all.list.iter().enumerate().map(row).collect()
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        _: &mut Vec<Control>,
        which: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        let (i, what) = (which / BUTTONS, which % BUTTONS);
        let done = match which {
            NEW => {
                view.edit_scenario(None, cx);
                return false;
            }
            COMPARE => {
                view.ask_results(cx);
                return false;
            }
            _ if what == EDIT => {
                view.edit_scenario(Some(i), cx);
                return false;
            }
            _ if what == SHOW => view.book.show_scenario(self.sheet, i),
            _ => {
                let mut all = self.all.clone();
                if i < all.list.len() {
                    all.list.remove(i);
                }
                all.shown = None;
                view.book.set_scenarios(self.sheet, all)
            }
        };
        if let Err(e) = done {
            view.message = Some(short_message(&e));
        }
        self.all = view.book.scenarios(self.sheet);
        view.after_book_change(cx);
        false
    }

    fn apply(
        &self,
        _: &mut SheetView,
        _: &[Control],
        _: &mut Context<SheetView>,
    ) -> Result<(), String> {
        Ok(())
    }
}

const NAME: usize = 0;
const CELLS: usize = 1;
const NOTE: usize = 2;
const LOCKED: usize = 3;
const HIDDEN: usize = 4;
const VALUES: usize = 5;

struct Editor {
    sheet: usize,
    which: Option<usize>,
    /// The cells with a box for their value, and what the reader calls them.
    cells: Vec<(CellRef, SharedString)>,
}

impl Editor {
    /// The cells named in the box, in order.
    fn named(
        &self,
        view: &SheetView,
        controls: &[Control],
        cx: &gpui::App,
    ) -> Option<Vec<CellRef>> {
        let named = view
            .book
            .areas_named(self.sheet, &text(controls, CELLS, cx));
        let (sheet, areas) = named.filter(|(s, _)| *s == self.sheet)?;
        let _ = sheet;
        let size = |r: &Rect| u64::from(r.rows()) * u64::from(r.cols());
        if areas.iter().map(size).sum::<u64>() > MAX_SCENARIO_CELLS as u64 {
            return None;
        }
        let of = |r: Rect| {
            (r.top..=r.bottom)
                .flat_map(move |row| (r.left..=r.right).map(move |col| CellRef { row, col }))
        };
        Some(areas.into_iter().flat_map(of).collect())
    }

    /// Gives each named cell a box, keeping what was typed.
    fn follow(
        &mut self,
        view: &SheetView,
        controls: &mut Vec<Control>,
        cx: &mut Context<SheetView>,
    ) {
        let Some(cells) = self.named(view, controls, cx) else {
            return;
        };
        if cells.iter().eq(self.cells.iter().map(|c| &c.0)) {
            return;
        }
        let mut old: Vec<(CellRef, Control)> = Vec::new();
        for (cell, control) in self.cells.iter().zip(controls.drain(VALUES..)) {
            old.push((cell.0, control));
        }
        self.cells.clear();
        for at in cells {
            let label = match view.book.label_of(self.sheet, at) {
                Some(l) => format!("{} {l}", cell_name(at)),
                None => cell_name(at),
            };
            self.cells.push((at, label.into()));
            let place = old.iter().position(|(o, _)| *o == at);
            controls.push(match place {
                Some(p) => old.swap_remove(p).1,
                None => {
                    let now = text_of(&view.book.value_at(self.sheet, at));
                    view.new_field(&now, "a number or a text", cx)
                }
            });
        }
    }
}

impl Dialog for Editor {
    fn title(&self) -> SharedString {
        match self.which {
            None => "New scenario".into(),
            Some(_) => "Change scenario".into(),
        }
    }

    fn beside(&self) -> bool {
        true
    }

    fn ranges(&self) -> &'static [usize] {
        &[CELLS]
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        let mut rows = vec![
            Row::new("Name", [NAME]),
            Row::new("Changing cells", [CELLS]),
        ];
        let values = self.cells.iter().enumerate();
        rows.extend(values.map(|(i, (_, label))| Row::new(label.clone(), [VALUES + i])));
        rows.push(Row::new("Note", [NOTE]));
        rows.push(Row::new("Cannot be changed on a protected sheet", [LOCKED]));
        rows.push(Row::new("Hidden on a protected sheet", [HIDDEN]));
        rows
    }

    fn preview(
        &mut self,
        view: &mut SheetView,
        controls: &mut Vec<Control>,
        cx: &mut Context<SheetView>,
    ) {
        self.follow(view, controls, cx);
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let name = text(controls, NAME, cx).trim().to_owned();
        if name.is_empty() {
            return Err("Give the scenario a name".into());
        }
        let mut all = view.book.scenarios(self.sheet);
        let lower = name.to_lowercase();
        let other =
            |(i, s): (usize, &Scenario)| Some(i) != self.which && s.name.to_lowercase() == lower;
        if all.list.iter().enumerate().any(other) {
            return Err(format!("There is a scenario {name} already"));
        }
        let Some(cells) = self.named(view, controls, cx) else {
            return Err(format!(
                "Select up to {MAX_SCENARIO_CELLS} cells of this sheet to change"
            ));
        };
        let mut values = Vec::new();
        for (i, at) in cells.into_iter().enumerate() {
            let typed = text(controls, VALUES + i, cx);
            // What is not shown as it is typed: 5% is 0.05.
            let value = match parse_entry(&typed, view.book.workbook().date1904) {
                Ok(Entry::Value { value, .. }) => text_of(&value),
                Ok(Entry::Clear) => String::new(),
                _ => return Err(format!("{} needs a number or a text", cell_name(at))),
            };
            values.push((at, value));
        }
        let old = self.which.and_then(|i| all.list.get(i)).cloned();
        let new = Scenario {
            name,
            note: text(controls, NOTE, cx).trim().chars().take(250).collect(),
            cells: values,
            locked: checked(controls, LOCKED),
            hidden: checked(controls, HIDDEN),
            ..old.unwrap_or_default()
        };
        match self.which.and_then(|i| all.list.get_mut(i)) {
            Some(s) => *s = new,
            None => all.list.push(new),
        }
        let done = view.book.set_scenarios(self.sheet, all);
        done.map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        view.open_scenarios(cx);
        Ok(())
    }
}

/// Asks for the cells to compare.
struct Results {
    sheet: usize,
}

impl Dialog for Results {
    fn title(&self) -> SharedString {
        "Compare the scenarios on a new sheet".into()
    }

    fn confirm(&self) -> &'static str {
        "Compare"
    }

    fn beside(&self) -> bool {
        true
    }

    fn ranges(&self) -> &'static [usize] {
        &[0]
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![Row::new("Results in", [0])]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let areas = view.book.areas_named(self.sheet, &text(controls, 0, cx));
        let Some((sheet, areas)) = areas.filter(|(s, _)| *s == self.sheet) else {
            return Err("Select the cells with the results on this sheet".into());
        };
        let made = view.book.compare_scenarios(sheet, &areas);
        let made = made.map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        view.set_sheet(made, cx);
        Ok(())
    }
}

impl SheetView {
    /// Opens the list of scenarios of this sheet.
    pub fn open_scenarios(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let all = self.book.scenarios(self.sheet);
        let sheet = self.sheet;
        self.open_form(Manager { sheet, all }, Vec::new(), cx);
    }

    fn edit_scenario(&mut self, which: Option<usize>, cx: &mut Context<Self>) {
        let all = self.book.scenarios(self.sheet);
        let old = which.and_then(|i| all.list.get(i)).cloned();
        let names = |cells: &[(CellRef, String)]| {
            let names: Vec<String> = cells.iter().map(|c| cell_name(c.0)).collect();
            names.join(",")
        };
        // A new one is mostly about the same cells as the last.
        let cells = match old.as_ref().or(all.list.last()) {
            Some(s) => names(&s.cells),
            None => {
                let r = self.rect();
                match u64::from(r.rows()) * u64::from(r.cols()) <= MAX_SCENARIO_CELLS as u64 {
                    true => r.name(),
                    false => Rect::cell(self.sel.active).name(),
                }
            }
        };
        let blank = Scenario {
            locked: true,
            ..Scenario::default()
        };
        let known = old.clone().unwrap_or(blank);
        let mut controls = vec![
            self.new_field(&known.name, "such as Good year", cx),
            self.new_field(&cells, "B1:B3", cx),
            self.new_field(&known.note, "", cx),
            Control::Check(known.locked),
            Control::Check(known.hidden),
        ];
        let mut form = Editor {
            sheet: self.sheet,
            which,
            cells: Vec::new(),
        };
        form.follow(self, &mut controls, cx);
        for ((at, _), control) in form.cells.iter().zip(&mut controls[VALUES..]) {
            if let Some((_, value)) = known.cells.iter().find(|c| c.0 == *at) {
                *control = self.new_field(value, "a number or a text", cx);
            }
        }
        self.open_form(form, controls, cx);
    }

    fn ask_results(&mut self, cx: &mut Context<Self>) {
        let all = self.book.scenarios(self.sheet);
        let known: Vec<Rect> = match all.results.is_empty() {
            false => all.results.iter().map(|r| Rect::from(*r)).collect(),
            true => self.book.guessed_results(self.sheet, &all),
        };
        let names: Vec<String> = known.iter().map(Rect::name).collect();
        let controls = vec![self.new_field(&names.join(","), "such as B5", cx)];
        let form = Results { sheet: self.sheet };
        self.open_form(form, controls, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(row: u32, col: u32) -> CellRef {
        CellRef { row, col }
    }

    fn book() -> Book {
        let mut b = Book::new();
        for (row, (label, value)) in [
            ("मूल्य", "100"),
            ("Count", "3"),
            ("Total", "=B1*B2"),
            ("Tax", "=B3*0.13"),
        ]
        .into_iter()
        .enumerate()
        {
            b.enter(0, at(row as u32, 0), label).unwrap();
            b.enter(0, at(row as u32, 1), value).unwrap();
        }
        let one = |name: &str, price: &str, count: &str| Scenario {
            name: name.into(),
            cells: vec![(at(0, 1), price.into()), (at(1, 1), count.into())],
            ..Scenario::default()
        };
        let all = Scenarios {
            list: vec![one("Good", "120", "10"), one("खराब", "80", "1")],
            ..Scenarios::default()
        };
        b.set_scenarios(0, all).unwrap();
        b
    }

    fn number(b: &Book, sheet: usize, at: CellRef) -> f64 {
        match *b.value_at(sheet, at) {
            CellValue::Number(n) => n,
            ref v => panic!("{v:?}"),
        }
    }

    #[test]
    fn showing_one_is_one_step() {
        let mut b = book();
        b.show_scenario(0, 1).unwrap();
        assert_eq!(number(&b, 0, at(2, 1)), 80.0);
        assert_eq!(b.scenarios(0).shown, Some(1));
        assert!(b.undo());
        assert_eq!(number(&b, 0, at(2, 1)), 300.0);
        assert_eq!(b.scenarios(0).shown, None);
    }

    #[test]
    fn a_new_sheet_compares_them() {
        let mut b = book();
        let all = b.scenarios(0);
        assert_eq!(b.guessed_results(0, &all), [Rect::cell(at(3, 1))]);
        let results = [Rect::spanning(at(2, 1), at(3, 1))];
        assert_eq!(b.compare_scenarios(0, &results).unwrap(), 1);
        let text = |row, col| b.shown(1, at(row, col)).text.unwrap_or_default();
        assert_eq!(
            [text(2, 1), text(2, 2), text(2, 3)],
            ["Now", "Good", "खराब"]
        );
        assert_eq!(
            [text(4, 0), text(4, 1), text(4, 2)],
            ["मूल्य (B1)", "100", "120"]
        );
        assert_eq!(
            [text(7, 0), text(7, 1), text(7, 2), text(7, 3)],
            ["Total (B3)", "300", "1200", "80"]
        );
        assert_eq!([text(8, 2), text(8, 3)], ["156", "10.4"]);
        // The workbook itself was not changed.
        assert_eq!(number(&b, 0, at(2, 1)), 300.0);
        assert!(b.undo());
        assert_eq!(b.sheet_count(), 1);
    }

    #[test]
    fn they_follow_rows_that_move() {
        let mut b = book();
        b.insert(0, ed_model::sheet_ops::Axis::Rows, 1, 2).unwrap();
        assert_eq!(b.scenarios(0).list[0].cells[1].0, at(3, 1));
        b.show_scenario(0, 0).unwrap();
        assert_eq!(number(&b, 0, at(4, 1)), 1200.0);
        assert!(b.undo());
        assert!(b.undo());
        assert_eq!(b.scenarios(0).list[0].cells[1].0, at(1, 1));
    }
}
