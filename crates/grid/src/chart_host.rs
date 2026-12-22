//! A chart that belongs to another document, such as a slide, with its
//! numbers in a small sheet. The sheet holds the chart as one of its own
//! while it is edited, so that everything a chart on a sheet can do works.

use std::sync::Arc;

use ed_chart::{Chart, Kind, Stacking};
use ed_model::sheet::{Anchor, CellRef, ChartPart, Corner, DrawingKind, SheetDrawing, Workbook};
use gpui::Context;

use crate::book::Book;
use crate::chart_edit::take_series;
use crate::chart_form::by_rows;
use crate::charts::{LOOK, refs_in};
use crate::nav::Rect;
use crate::view::SheetView;

/// Where the chart is in its book.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostedChart {
    pub sheet: usize,
    index: usize,
    /// It shows all of the table its cells are in, and goes on to when the
    /// table grows.
    whole: bool,
}

impl Book {
    /// A book of `wb` with the chart `xml`, which no undo takes out again.
    pub fn with_chart(mut wb: Workbook, xml: &str) -> Option<(Book, HostedChart)> {
        if wb.sheets.is_empty() {
            return None;
        }
        // Far from the cells, where nobody sees it twice.
        let far = |col| Corner {
            cell: CellRef { row: 0, col },
            dx: 0,
            dy: 0,
        };
        let drawing = SheetDrawing {
            name: "Chart".into(),
            anchor: Anchor::Cells {
                from: far(16_000),
                to: far(16_008),
                sized: false,
            },
            kind: DrawingKind::Chart(ChartPart {
                refs: refs_in(xml),
                xml: xml.into(),
            }),
            source: None,
        };
        let index = wb.sheets[0].drawings.len();
        wb.sheets[0].drawings.push(drawing);
        let mut book = Book::from_workbook(wb);
        // The sheet with the numbers shows it.
        let sheet = book.chart_cells_used(0, index).map_or(0, |u| u.0);
        if sheet != 0 {
            let mut wb = book.workbook().clone();
            let drawing = wb.sheets[0].drawings.pop()?;
            wb.sheets[sheet].drawings.push(drawing);
            let index = wb.sheets[sheet].drawings.len() - 1;
            book = Book::from_workbook(wb);
            return book.hosted(sheet, index);
        }
        book.hosted(sheet, index)
    }

    fn hosted(self, sheet: usize, index: usize) -> Option<(Book, HostedChart)> {
        self.chart(sheet, index)?;
        let mut h = HostedChart {
            sheet,
            index,
            whole: false,
        };
        h.whole = self.chart_table(&h).is_some_and(|(used, all)| used == all);
        Some((self, h))
    }

    /// The chart with what its cells hold now.
    pub fn hosted_chart(&self, h: &HostedChart) -> Option<Arc<Chart>> {
        self.chart(h.sheet, h.index)
    }

    /// The workbook without the chart, as it goes into the document.
    pub fn without_chart(&self, h: &HostedChart) -> Workbook {
        let mut wb = self.workbook().clone();
        if let Some(s) = wb.sheets.get_mut(h.sheet)
            && h.index < s.drawings.len()
        {
            s.drawings.remove(h.index);
        }
        wb
    }

    /// The cells the chart uses, and the table around them.
    fn chart_table(&self, h: &HostedChart) -> Option<(Rect, Rect)> {
        let (sheet, used) = self.chart_cells_used(h.sheet, h.index)?;
        let all = self.region(sheet, used.top_left());
        (sheet == h.sheet).then_some((used, all))
    }

    /// Lets the chart show a table that has grown or shrunk. Says whether
    /// that changed it.
    pub fn follow_table(&mut self, h: &mut HostedChart) -> bool {
        let Some((used, all)) = self.chart_table(h) else {
            return false;
        };
        if used == all || !h.whole || all.top_left() != used.top_left() {
            h.whole = used == all;
            return false;
        }
        let Some(chart) = self.chart(h.sheet, h.index) else {
            return false;
        };
        let kind = Kind::of(&chart).unwrap_or(Kind::Column(Stacking::Beside));
        let rows = Some(by_rows(&chart));
        let Ok(new) = self.chart_from_as(h.sheet, all, kind, &LOOK, rows) else {
            return false;
        };
        let mut c = Chart::clone(&chart);
        take_series(&mut c, new);
        self.change_chart(h.sheet, h.index, "Chart cells", c)
            .is_ok()
    }
}

impl SheetView {
    /// Chooses the chart, so that the chart commands are about it.
    pub fn choose_chart(&mut self, h: &HostedChart, cx: &mut Context<Self>) {
        self.set_sheet(h.sheet, cx);
        self.drawings.picked = Some(h.index);
        cx.notify();
    }

    /// Changes the book without the user's typing: [`Book::follow_table`].
    pub fn follow_table(&mut self, h: &mut HostedChart, cx: &mut Context<Self>) {
        // An undone step must not come back at once.
        if !self.book.can_redo() && self.book.follow_table(h) {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use ed_chart::{Cell, Look, Table};

    use super::*;

    fn at(row: u32, col: u32) -> CellRef {
        CellRef { row, col }
    }

    /// The numbers Office begins with, and a chart of them.
    fn begin() -> (Book, HostedChart) {
        let rows = Kind::Column(Stacking::Beside).sample();
        let mut book = Book::new();
        for (r, row) in rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                let text = match cell {
                    Cell::Text(t) => t.clone(),
                    Cell::Number(v) => v.to_string(),
                    Cell::Empty => continue,
                };
                book.enter(0, at(r as u32, c as u32), &text).unwrap();
            }
        }
        let look = Look {
            text_size: 12.0,
            framed: false,
        };
        let table = Table::from_rows(&rows, "Sheet1");
        let chart = Kind::Column(Stacking::Beside).chart(&table, &look);
        Book::with_chart(book.workbook().clone(), &ed_chart::write(&chart)).unwrap()
    }

    #[test]
    fn a_new_row_and_column_join_the_chart() {
        let (mut book, mut h) = begin();
        assert!(!book.can_undo());
        assert!(!book.follow_table(&mut h));
        book.enter(0, at(5, 0), "काठमाडौँ").unwrap();
        assert!(book.follow_table(&mut h));
        book.enter(0, at(5, 1), "7").unwrap();
        book.follow_table(&mut h);
        let chart = book.hosted_chart(&h).unwrap();
        let series = &chart.plots[0].series;
        assert_eq!(series.len(), 3);
        assert_eq!(
            series[0].values.formula.as_deref(),
            Some("Sheet1!$B$2:$B$6")
        );
        assert_eq!(series[0].values.cells[4], Cell::Number(7.0));
        let names = series[0].categories.as_ref().unwrap();
        assert_eq!(names.cells[4], Cell::Text("काठमाडौँ".into()));
        book.enter(0, at(0, 4), "Series 4").unwrap();
        book.enter(0, at(1, 4), "3").unwrap();
        book.follow_table(&mut h);
        assert_eq!(book.hosted_chart(&h).unwrap().plots[0].series.len(), 4);
        // The document gets the cells only.
        assert!(book.without_chart(&h).sheets[0].drawings.is_empty());
    }

    #[test]
    fn a_chart_of_some_cells_stays_with_them() {
        let (book, h) = begin();
        let mut wb = book.without_chart(&h);
        wb.sheets[0].cells.retain(|c, _| c.col < 4);
        let rows = Kind::Column(Stacking::Beside).sample();
        let two: Vec<Vec<Cell>> = rows.iter().map(|r| r[..2].to_vec()).collect();
        let look = Look {
            text_size: 12.0,
            framed: false,
        };
        let chart = Kind::Column(Stacking::Beside).chart(&Table::from_rows(&two, "Sheet1"), &look);
        let (mut book, mut h) = Book::with_chart(wb, &ed_chart::write(&chart)).unwrap();
        book.enter(0, at(5, 0), "More").unwrap();
        assert!(!book.follow_table(&mut h));
        assert_eq!(book.hosted_chart(&h).unwrap().plots[0].series.len(), 1);
    }
}
