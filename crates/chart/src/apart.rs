//! The numbers a chart has stored, as a table: for charts whose workbook is
//! missing or cannot be read.

use crate::kinds::letters;
use crate::model::{Cell, Chart, Data, ErrorSize};

/// The columns of a worksheet.
const MAX_COLUMNS: usize = 16_384;

#[derive(Default)]
struct Columns(Vec<(Cell, Vec<Cell>)>);

impl Columns {
    fn add(&mut self, head: Cell, d: &mut Data, sheet: &str) {
        d.levels = 1;
        self.0.push((head, d.cells.clone()));
        d.formula = Some(place(self.0.len() - 1, d.cells.len(), sheet));
    }
}

fn place(column: usize, cells: usize, sheet: &str) -> String {
    let l = letters(column);
    format!("{sheet}!${l}$2:${l}${}", cells.max(1) + 1)
}

impl Chart {
    /// Lays the stored numbers out as rows, with headings in the first, and
    /// lets the chart take them from there on the sheet called `sheet`,
    /// whose name needs no quotes. None if there is nothing to lay out, or
    /// more than a sheet can hold.
    pub fn take_apart(&mut self, sheet: &str) -> Option<Vec<Vec<Cell>>> {
        let mut columns = Columns::default();
        let titles = self.axes.iter_mut().filter_map(|a| a.title.as_mut());
        for t in self.title.iter_mut().chain(titles) {
            if let Some(t) = &mut t.text {
                t.formula = None;
            }
        }
        // The names, or X values, that the next series probably shares.
        let mut names: Option<(usize, Vec<Cell>)> = None;
        for s in self.plots.iter_mut().flat_map(|p| &mut p.series) {
            for e in &mut s.errors {
                if let ErrorSize::Custom { plus, minus } = &mut e.size {
                    (plus.formula, minus.formula) = (None, None);
                }
            }
            if let Some(d) = &mut s.categories {
                match &names {
                    Some((at, cells)) if *cells == d.cells => {
                        d.levels = 1;
                        d.formula = Some(place(*at, d.cells.len(), sheet));
                    }
                    _ => {
                        names = Some((columns.0.len(), d.cells.clone()));
                        columns.add(Cell::Empty, d, sheet);
                    }
                }
            } else if columns.0.is_empty() {
                // The first column is for names, even if there are none.
                let none = vec![Cell::Empty; s.values.cells.len()];
                columns.0.push((Cell::Empty, none));
            }
            let at = letters(columns.0.len());
            let head = match &mut s.name {
                Some(name) => {
                    name.formula = Some(format!("{sheet}!${at}$1"));
                    Cell::Text(name.text.clone())
                }
                None => Cell::Empty,
            };
            columns.add(head, &mut s.values, sheet);
            if let Some(d) = &mut s.sizes {
                columns.add(Cell::Text("Size".into()), d, sheet);
            }
            if columns.0.len() > MAX_COLUMNS {
                return None;
            }
        }
        let rows = columns.0.iter().map(|c| c.1.len()).max()?;
        let cells = rows.checked_mul(columns.0.len())?;
        // Long columns beside many short ones would fill the memory.
        if cells > 4_000_000 {
            return None;
        }
        let mut out = vec![columns.0.iter().map(|c| c.0.clone()).collect::<Vec<_>>()];
        out.extend((0..rows).map(|r| {
            let cell = |c: &(Cell, Vec<Cell>)| c.1.get(r).cloned().unwrap_or_default();
            columns.0.iter().map(cell).collect()
        }));
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Plot, Series, TextSource};

    fn numbers(v: &[f64]) -> Data {
        Data {
            formula: Some("[1]Elsewhere!$X$9:$X$11".into()),
            cells: v.iter().map(|v| Cell::Number(*v)).collect(),
            levels: 1,
            ..Data::default()
        }
    }

    fn series(name: &str, categories: Data, values: &[f64]) -> Series {
        Series {
            name: Some(TextSource {
                formula: None,
                text: name.into(),
            }),
            categories: Some(categories),
            values: numbers(values),
            ..Series::default()
        }
    }

    #[test]
    fn stored_numbers_become_a_table() {
        let names = Data {
            cells: vec![Cell::Text("काठमाडौँ".into()), Cell::Text("Pokhara".into())],
            ..Data::default()
        };
        let mut own = series("C", numbers(&[1.0, 2.0, 3.0]), &[7.0, 8.0, 9.0]);
        own.sizes = Some(numbers(&[4.0, 5.0, 6.0]));
        let plot = Plot {
            series: vec![
                series("A", names.clone(), &[1.5, 2.5]),
                series("B", names, &[3.5]),
                own,
            ],
            ..Plot::default()
        };
        let mut chart = Chart {
            plots: vec![plot],
            ..Chart::default()
        };
        let rows = chart.take_apart("Sheet1").unwrap();
        let text = |t: &str| Cell::Text(t.into());
        let n = Cell::Number;
        assert_eq!(
            rows[0],
            [
                Cell::Empty,
                text("A"),
                text("B"),
                Cell::Empty,
                text("C"),
                text("Size")
            ]
        );
        assert_eq!(
            rows[2],
            [text("Pokhara"), n(2.5), Cell::Empty, n(2.0), n(8.0), n(5.0)]
        );
        assert_eq!(rows.len(), 4);
        let s = &chart.plots[0].series;
        let from = |d: &Data| d.formula.clone().unwrap();
        assert_eq!(from(&s[1].values), "Sheet1!$C$2:$C$2");
        assert_eq!(from(s[1].categories.as_ref().unwrap()), "Sheet1!$A$2:$A$3");
        assert_eq!(from(s[2].categories.as_ref().unwrap()), "Sheet1!$D$2:$D$4");
        assert_eq!(from(s[2].sizes.as_ref().unwrap()), "Sheet1!$F$2:$F$4");
        let name = s[2].name.as_ref().unwrap();
        assert_eq!(name.formula.as_deref(), Some("Sheet1!$E$1"));
    }

    #[test]
    fn nothing_makes_no_table() {
        assert_eq!(Chart::default().take_apart("Sheet1"), None);
    }
}
