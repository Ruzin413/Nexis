//! Forecast Sheet: a list of values over time goes on a new sheet with what is
//! likely to follow, how far that may be off, and a chart.

use std::collections::HashSet;

use ed_chart::{ChartColor, Fill, Kind as ChartType, Stacking, ThemeSlot};
use ed_formula::{column_name, times_after};
use ed_model::sheet::{Anchor, CellRef, CellValue, Corner, DrawingKind, SheetDrawing, SheetPart};
use gpui::{Context, SharedString};

use crate::book::{Book, BookError};
use crate::charts::{LOOK, chart_part};
use crate::entry::Entry;
use crate::form::{Control, Dialog, Row, choice, chosen, text};
use crate::format::{Kind, is_general, kind};
use crate::nav::Rect;
use crate::view::{SheetView, short_message};

const LABEL: &str = "Forecast sheet";
/// Most values worked out for later.
const MOST: usize = 10_000;
/// Units of drawings in a pixel.
const UNIT: i64 = 9525;

/// What to work out.
#[derive(Clone, Debug)]
pub(crate) struct Plan {
    pub times: Rect,
    pub values: Rect,
    /// How many values to add.
    pub more: usize,
    /// How sure the bounds are, below 1.
    pub sure: f64,
    /// Values in a season: 0 for none, 1 to find out.
    pub season: u32,
    /// Fills gaps from the values around, or takes them for zero.
    pub fill: bool,
    pub columns: bool,
}

/// The cells of a row or column in order.
fn cells(r: Rect) -> impl Iterator<Item = CellRef> {
    (r.top..=r.bottom).flat_map(move |row| (r.left..=r.right).map(move |col| CellRef { row, col }))
}

fn value(value: CellValue) -> Entry {
    Entry::Value {
        value,
        format: None,
    }
}

impl Book {
    /// Makes the sheet after `sheet`, as one undo step, and says which it is.
    pub(crate) fn make_forecast(&mut self, sheet: usize, plan: &Plan) -> Result<usize, BookError> {
        let refuse = |why| Err(BookError::Refused(why));
        let one_line = |r: Rect| r.rows() == 1 || r.cols() == 1;
        let (rows, cols) = self.extent(sheet);
        let used = |r: Rect| Rect {
            bottom: r.bottom.min(rows.max(r.top + 1) - 1),
            right: r.right.min(cols.max(r.left + 1) - 1),
            ..r
        };
        let count = |r: Rect| u64::from(r.rows()) * u64::from(r.cols());
        if !one_line(plan.times) || !one_line(plan.values) {
            return refuse("The times and the values have to be one column or row each");
        }
        if count(plan.times) != count(plan.values) {
            return refuse("There have to be as many times as values");
        }
        let (times, values) = (used(plan.times), used(plan.values));
        let text_at = |at: CellRef| match &*self.value_at(sheet, at) {
            CellValue::Text(t) if !t.trim().is_empty() => Some(t.trim().to_owned()),
            _ => None,
        };
        let names = (text_at(times.top_left()), text_at(values.top_left()));
        let mut known: Vec<(f64, Option<f64>)> = Vec::new();
        let mut first = None;
        for (t, v) in cells(times).zip(cells(values)) {
            let CellValue::Number(time) = *self.value_at(sheet, t) else {
                continue;
            };
            let number = match *self.value_at(sheet, v) {
                CellValue::Number(n) => Some(n),
                CellValue::Error(_) => {
                    return refuse("One of the values is an error");
                }
                _ => None,
            };
            first.get_or_insert((t, v));
            known.push((time, number));
        }
        // What is missing at the end is to be guessed, not known.
        known.sort_by(|a, b| a.0.total_cmp(&b.0));
        known.dedup_by(|later, kept| {
            let same = later.0 == kept.0;
            if same && kept.1.is_none() {
                kept.1 = later.1;
            }
            same && (later.1.is_none() || later.1 == kept.1)
        });
        while known.last().is_some_and(|k| k.1.is_none()) {
            known.pop();
        }
        let with_value = known.iter().filter(|k| k.1.is_some()).count();
        let (Some((time_cell, value_cell)), true) = (first, with_value > 1) else {
            return refuse("There have to be two times with values at least");
        };
        let all: Vec<f64> = known.iter().map(|k| k.0).collect();
        if all.windows(2).any(|w| w[0] == w[1]) {
            return refuse(
                "One of the times has several values; add them up first, for example with a pivot table",
            );
        }
        let more = plan.more.clamp(1, MOST);
        let Some(next) = times_after(&all, more, self.workbook().date1904) else {
            return refuse(
                "The times have to be at even steps, such as every day or month, with few left out",
            );
        };
        let codes =
            [time_cell, value_cell].map(|at| self.cell_style(sheet, at).number_format.clone());
        let guessed_code = match is_general(&codes[1]) {
            true => "0.00".to_owned(),
            false => codes[1].clone(),
        };

        let last = known.len() as u32 + 1;
        let value_name = names.1.unwrap_or_else(|| "Values".into());
        let mut taken = HashSet::new();
        let headings = [
            names.0.unwrap_or_else(|| "Time".into()),
            value_name.clone(),
            format!("Forecast({value_name})"),
            "Lower bound".into(),
            "Upper bound".into(),
        ]
        .map(|mut name| {
            while !taken.insert(name.to_lowercase()) {
                name.push('2');
            }
            name
        });
        let mut entries = Vec::with_capacity(known.len() * 2 + more * 4 + 8);
        let mut put = |row: u32, col: u32, e: Entry| entries.push((CellRef { row, col }, e));
        for (col, name) in headings.into_iter().enumerate() {
            put(0, col as u32, value(CellValue::Text(name)));
        }
        for (i, (time, number)) in known.iter().enumerate() {
            let row = i as u32 + 1;
            put(row, 0, value(CellValue::Number(*time)));
            if let Some(n) = number {
                put(row, 1, value(CellValue::Number(*n)));
                // The lines of the chart start where the known one ends.
                if row + 1 == last {
                    for col in 2..5 {
                        put(row, col, value(CellValue::Number(*n)));
                    }
                }
            }
        }
        let read = format!("$B$2:$B${last},$A$2:$A${last}");
        let (season, fill) = (plan.season, u8::from(plan.fill));
        for (i, time) in next.iter().enumerate() {
            let row = last + i as u32;
            let line = row + 1;
            put(row, 0, value(CellValue::Number(*time)));
            let guess = format!("FORECAST.ETS(A{line},{read},{season},{fill})");
            put(row, 2, Entry::Formula(guess));
            for (col, sign) in [(3, '-'), (4, '+')] {
                let sure = plan.sure;
                let bound = format!(
                    "C{line}{sign}FORECAST.ETS.CONFINT(A{line},{read},{sure},{season},{fill})"
                );
                put(row, col, Entry::Formula(bound));
            }
        }
        let end = last + more as u32 - 1;
        let to = sheet + 1;
        self.as_one(LABEL, |book| {
            book.add_sheet_at(to)?;
            let more = (2..100).map(|n| format!("Forecast {n}"));
            let mut names = std::iter::once("Forecast".to_owned()).chain(more);
            names.any(|name| book.rename_sheet(to, &name).is_ok());
            book.enter_all(to, LABEL, entries)?;
            let cols = |left, right| Rect {
                top: 1,
                left,
                bottom: end,
                right,
            };
            for (r, code) in [
                (cols(0, 0), &codes[0]),
                (cols(1, 1), &codes[1]),
                (cols(2, 4), &guessed_code),
            ] {
                book.format_ranges(to, &[r], LABEL, |s| s.number_format.clone_from(code))?;
            }
            for col in 0..5 {
                book.set_col_width(to, col, Some(if col == 2 { 22.0 } else { 16.0 }))?;
            }
            let whole = Rect {
                top: 0,
                ..cols(0, 4)
            };
            book.create_table(to, whole, true, None)?;
            book.forecast_chart(to, whole, plan.columns)
        })?;
        Ok(to)
    }

    /// The chart beside the table: known values, the forecast and its bounds.
    fn forecast_chart(&mut self, sheet: usize, all: Rect, columns: bool) -> Result<(), BookError> {
        const WHY: BookError = BookError::Refused("The chart of the forecast cannot be made");
        let kind = match columns {
            true => ChartType::Column(Stacking::Beside),
            false => ChartType::Line(Stacking::Beside),
        };
        let mut chart = self.chart_from(sheet, all, kind, &LOOK).map_err(|_| WHY)?;
        let series = &mut chart.plots.first_mut().ok_or(WHY)?.series;
        // Times that are plain numbers look like values of their own.
        if series.len() == 5 {
            let times = series.remove(0).values;
            for s in series.iter_mut() {
                s.categories = Some(times.clone());
            }
        }
        for (i, s) in series.iter_mut().enumerate() {
            s.index = i;
            // One color for what is known, one for what is guessed.
            let slot = match i {
                0 => ThemeSlot::Accent(0),
                _ => ThemeSlot::Accent(1),
            };
            let color = Fill::Solid(ChartColor::theme(slot));
            if columns {
                s.shape.fill = color;
            } else {
                s.shape.line = color;
                s.shape.line_width = Some(if i < 2 { 2.25 } else { 1.0 });
            }
        }
        let from = Corner {
            cell: CellRef { row: 1, col: 6 },
            dx: 0,
            dy: 0,
        };
        let anchor = Anchor::Cell {
            from,
            width: 640 * UNIT,
            height: 340 * UNIT,
        };
        let part = DrawingKind::Chart(chart_part(chart));
        let list = vec![SheetDrawing::new("Chart 1", anchor, part)];
        self.set_part(LABEL, sheet, SheetPart::Drawings(list))
    }
}

const TIMES: usize = 0;
const VALUES: usize = 1;
const MORE: usize = 2;
const SURE: usize = 3;
const SEASON: usize = 4;
const FILL: usize = 5;
const CHART: usize = 6;

struct Forecast {
    sheet: usize,
}

impl Dialog for Forecast {
    fn title(&self) -> SharedString {
        "Forecast on a new sheet".into()
    }

    fn confirm(&self) -> &'static str {
        "Create"
    }

    fn beside(&self) -> bool {
        true
    }

    fn ranges(&self) -> &'static [usize] {
        &[TIMES, VALUES]
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![
            Row::new("Dates or times", [TIMES]),
            Row::new("Values", [VALUES]),
            Row::new("How many values to add", [MORE]),
            Row::new("How sure the bounds are, in percent", [SURE]),
            Row::new("Values in a season", [SEASON]),
            Row::new("Gaps", [FILL]),
            Row::new("Chart", [CHART]),
        ]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let area = |i: usize, what: &str| {
            let named = view.book.cells_named(self.sheet, &text(controls, i, cx));
            let here = named.filter(|(s, _)| *s == self.sheet);
            here.map(|h| h.1)
                .ok_or(format!("Select the cells with the {what} on this sheet"))
        };
        let number = |i: usize| {
            let typed = text(controls, i, cx);
            let typed = typed.trim().trim_end_matches('%').trim_end();
            ed_formula::parse_number(typed, false)
        };
        let more = number(MORE).filter(|n| (1.0..=MOST as f64).contains(n) && n.fract() == 0.0);
        let sure = number(SURE).filter(|n| (1.0..100.0).contains(n));
        let season = match text(controls, SEASON, cx).trim() {
            "" => Some(1),
            _ => number(SEASON)
                .filter(|n| (0.0..=8760.0).contains(n) && n.fract() == 0.0)
                // One value makes no season.
                .map(|n| if n == 1.0 { 0 } else { n as u32 }),
        };
        let plan = Plan {
            times: area(TIMES, "dates")?,
            values: area(VALUES, "values")?,
            more: more.ok_or("The number of values to add has to be from 1 to 10,000")? as usize,
            sure: sure.ok_or("The percent has to be from 1 to 99.9")? / 100.0,
            season: season.ok_or("A season has from 2 to 8,760 values; 0 stands for none")?,
            fill: chosen(controls, FILL) == 0,
            columns: chosen(controls, CHART) == 1,
        };
        let made = view.book.make_forecast(self.sheet, &plan);
        let made = made.map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        view.set_sheet(made, cx);
        Ok(())
    }
}

impl SheetView {
    /// Asks for the values over time to continue.
    pub fn open_forecast(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let selected = self.rect();
        let all = match selected.rows() > 1 && selected.cols() > 1 {
            true => selected,
            false => self.book.region(self.sheet, self.sel.active),
        };
        let last = CellRef {
            row: all.bottom,
            col: all.left,
        };
        // The first column with dates, or the first one; the values follow.
        let is_date = |col: u32| {
            let style = self.book.cell_style(self.sheet, CellRef { col, ..last });
            matches!(kind(&style.number_format), Kind::Date { .. })
        };
        let times = (all.left..all.right.min(all.left + 20)).find(|c| is_date(*c));
        let times = times.unwrap_or(all.left);
        let is_number = |col: u32| {
            let at = CellRef { col, ..last };
            matches!(&*self.book.value_at(self.sheet, at), CellValue::Number(_))
        };
        let values = (times + 1..=all.right.min(times + 20)).find(|c| is_number(*c));
        let values = values.unwrap_or((times + 1).min(all.right));
        let name = |col: u32| {
            let name = column_name(col);
            format!("{name}{}:{name}{}", all.top + 1, all.bottom + 1)
        };
        // As many as a third of what is known, as in Excel.
        let more = (all.rows().saturating_sub(1) / 3).clamp(1, 1000);
        let controls = vec![
            self.new_field(&name(times), "A1:A25", cx),
            self.new_field(&name(values), "B1:B25", cx),
            self.new_field(&more.to_string(), "8", cx),
            self.new_field("95", "95", cx),
            self.new_field("", "found by itself", cx),
            choice(&["Filled from the values around", "Taken for zero"], 0),
            choice(&["Lines", "Columns"], 0),
        ];
        let form = Forecast { sheet: self.sheet };
        self.open_form(form, controls, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const Y: [f64; 24] = [
        112.0, 118.0, 132.0, 129.0, 121.0, 135.0, 148.0, 148.0, 136.0, 119.0, 104.0, 118.0, 115.0,
        126.0, 141.0, 135.0, 125.0, 149.0, 170.0, 170.0, 158.0, 133.0, 114.0, 140.0,
    ];

    fn at(row: u32, col: u32) -> CellRef {
        CellRef { row, col }
    }

    fn column(col: u32, bottom: u32) -> Rect {
        Rect {
            top: 0,
            left: col,
            bottom,
            right: col,
        }
    }

    fn plan(bottom: u32) -> Plan {
        Plan {
            times: column(0, bottom),
            values: column(1, bottom),
            more: 3,
            sure: 0.95,
            season: 0,
            fill: true,
            columns: false,
        }
    }

    fn months() -> Book {
        let mut b = Book::new();
        b.enter(0, at(0, 0), "Month").unwrap();
        b.enter(0, at(0, 1), "बिक्री").unwrap();
        for (i, v) in Y.iter().enumerate() {
            let row = i as u32 + 1;
            let date = format!("{}-{:02}-01", 2023 + i / 12, i % 12 + 1);
            b.enter(0, at(row, 0), &date).unwrap();
            b.enter(0, at(row, 1), &v.to_string()).unwrap();
        }
        b
    }

    fn number(b: &Book, row: u32, col: u32) -> f64 {
        match *b.value_at(1, at(row, col)) {
            CellValue::Number(n) => n,
            ref other => panic!("{other:?} in {row}, {col}"),
        }
    }

    /// The numbers are those of the real Excel.
    #[test]
    fn months_go_on_beside_a_chart() {
        let mut b = months();
        let before = b.steps();
        assert_eq!(b.make_forecast(0, &plan(24)).unwrap(), 1);
        assert_eq!(b.steps(), before + 1);
        // January to March 2025.
        let days = [45658.0, 45689.0, 45717.0];
        assert_eq!([25, 26, 27].map(|row| number(&b, row, 0)), days);
        assert!((number(&b, 25, 2) - 138.69607025814878).abs() < 1e-8);
        let off = number(&b, 25, 4) - number(&b, 25, 2);
        assert!((off - 28.342985095907473).abs() < 1e-8);
        assert_eq!([2, 3, 4].map(|col| number(&b, 24, col)), [140.0; 3]);
        assert_eq!(
            *b.value_at(1, at(0, 2)),
            CellValue::Text("Forecast(बिक्री)".into())
        );
        assert_eq!(b.sheet(1).unwrap().tables.len(), 1);
        let chart = b.chart_from(1, column(1, 27), ChartType::Line(Stacking::Beside), &LOOK);
        assert!(chart.is_ok());
        assert_eq!(b.drawings(1).len(), 1);
        b.undo();
        assert_eq!(b.sheet_count(), 1);
        b.redo();
        assert_eq!(number(&b, 27, 0), 45717.0);
    }

    #[test]
    fn what_cannot_go_on() {
        let refused = |b: &mut Book, p: &Plan| {
            let (steps, sheets) = (b.steps(), b.sheet_count());
            let why = b.make_forecast(0, p).unwrap_err().to_string();
            assert_eq!((b.steps(), b.sheet_count()), (steps, sheets));
            why
        };
        let mut b = months();
        assert!(refused(&mut b, &plan(1)).contains("two times"));
        let short = Plan {
            values: column(1, 20),
            ..plan(24)
        };
        assert!(refused(&mut b, &short).contains("as many"));
        b.enter(0, at(5, 0), "2023-05-09").unwrap();
        assert!(refused(&mut b, &plan(24)).contains("even steps"));
        b.enter(0, at(5, 0), "2023-04-01").unwrap();
        assert!(refused(&mut b, &plan(24)).contains("several values"));
    }

    #[test]
    fn plain_numbers_are_times_too() {
        let mut b = Book::new();
        for i in 0..10u32 {
            b.enter(0, at(i, 0), &(i + 1).to_string()).unwrap();
            b.enter(0, at(i, 1), &(i * 2).to_string()).unwrap();
        }
        b.make_forecast(0, &plan(9)).unwrap();
        assert_eq!(number(&b, 11, 0), 11.0);
        assert!((number(&b, 13, 2) - 24.0).abs() < 1e-9);
        let xml = match &b.drawings(1)[0].kind {
            DrawingKind::Chart(part) => part.xml.to_string(),
            other => panic!("{other:?}"),
        };
        assert_eq!(xml.matches("<c:ser>").count(), 4, "{xml}");
    }
}
