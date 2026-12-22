//! What the ribbon says about the chosen chart and changes at a click.

use ed_chart::{Chart, Labels, LegendPosition};
use gpui::Context;

use crate::chart_edit as edit;
use crate::chart_form::{by_rows, thin_line};
use crate::charts::{ChartKind, LOOK};
use crate::view::SheetView;

/// What the chosen chart shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartLooks {
    pub title: bool,
    pub legend: Option<LegendPosition>,
    pub labels: bool,
    pub gridlines: bool,
    pub table: bool,
    /// It has axes: not a pie.
    pub axes: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartPart {
    Title,
    Labels,
    Gridlines,
    /// The numbers below the chart.
    Table,
}

fn looks(c: &Chart) -> ChartLooks {
    let all = edit::series(c);
    ChartLooks {
        title: c.title.is_some(),
        legend: c.legend.as_ref().map(|l| l.position),
        labels: !all.is_empty() && all.iter().all(|s| s.labels.is_some()),
        gridlines: value_axis(c).is_some_and(|i| c.axes[i].major_gridlines.is_some()),
        table: c.table.is_some(),
        axes: !c.axes.is_empty(),
    }
}

/// The axis whose lines help to read the values: the second of the chart's
/// first two.
fn value_axis(c: &Chart) -> Option<usize> {
    edit::axes(c).get(1).map(|a| a.0)
}

fn toggle(c: &mut Chart, part: ChartPart) {
    let now = looks(c);
    match part {
        ChartPart::Title if now.title => c.title = None,
        ChartPart::Title => edit::set_title(c, "Chart Title"),
        ChartPart::Labels => {
            for s in c.plots.iter_mut().flat_map(|p| &mut p.series) {
                s.point_labels.clear();
                s.labels = (!now.labels).then(|| {
                    s.labels.take().unwrap_or(Labels {
                        value: true,
                        ..Labels::default()
                    })
                });
            }
        }
        ChartPart::Gridlines => {
            if let Some(i) = value_axis(c) {
                c.axes[i].major_gridlines = (!now.gridlines).then(|| thin_line(0.15));
            }
        }
        ChartPart::Table => c.table = (!now.table).then(Default::default),
    }
}

impl SheetView {
    /// `None` when no chart is chosen.
    pub fn chart_looks(&self) -> Option<ChartLooks> {
        let index = self.drawings.picked?;
        self.book.chart(self.sheet, index).map(|c| looks(&c))
    }

    fn change_chosen(
        &mut self,
        label: &str,
        cx: &mut Context<Self>,
        f: impl FnOnce(&Self, &mut Chart) -> Result<(), String>,
    ) {
        let Some(index) = self.drawings.picked else {
            return;
        };
        let Some(old) = self.book.chart(self.sheet, index) else {
            return;
        };
        let mut chart = Chart::clone(&old);
        let done = f(self, &mut chart)
            .and_then(|()| self.book.change_chart(self.sheet, index, label, chart));
        self.message = done.err();
        self.after_book_change(cx);
        self.drawings.picked = Some(index);
        self.done(cx);
    }

    /// Shows a part of the chosen chart, or hides it.
    pub fn toggle_chart_part(&mut self, part: ChartPart, cx: &mut Context<Self>) {
        self.change_chosen("Change chart", cx, |_, c| {
            toggle(c, part);
            Ok(())
        });
        // A new title is there to be written over.
        if part == ChartPart::Title && self.chart_looks().is_some_and(|l| l.title) {
            self.open_chart(cx);
        }
    }

    pub fn set_chart_legend(&mut self, place: Option<LegendPosition>, cx: &mut Context<Self>) {
        self.change_chosen("Legend", cx, |_, c| {
            edit::set_legend(c, place);
            Ok(())
        });
    }

    /// Makes the rows the series instead of the columns, and back.
    pub fn switch_chart_rows(&mut self, cx: &mut Context<Self>) {
        self.change_chosen("Switch rows and columns", cx, |v, c| {
            let used = v.drawings.picked;
            let used = used.and_then(|i| v.book.chart_cells_used(v.sheet, i));
            let (sheet, r) = used.ok_or("The cells of this chart are not one table")?;
            let kind = ed_chart::Kind::of(c).unwrap_or(ChartKind::Column.into());
            let rows = Some(!by_rows(c));
            let new = v.book.chart_from_as(sheet, r, kind, &LOOK, rows)?;
            edit::take_series(c, new);
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_goes_on_and_off() {
        let table = ed_chart::Table {
            labels: None,
            columns: vec![Default::default(), Default::default()],
        };
        let kind = ed_chart::Kind::from(ChartKind::Column);
        let mut c = kind.chart(&table, &LOOK);
        let get = |c: &Chart, part| {
            let l = looks(c);
            match part {
                ChartPart::Title => l.title,
                ChartPart::Labels => l.labels,
                ChartPart::Gridlines => l.gridlines,
                ChartPart::Table => l.table,
            }
        };
        for part in [
            ChartPart::Title,
            ChartPart::Labels,
            ChartPart::Gridlines,
            ChartPart::Table,
        ] {
            let before = get(&c, part);
            toggle(&mut c, part);
            assert_eq!(get(&c, part), !before, "{part:?}");
            toggle(&mut c, part);
            assert_eq!(get(&c, part), before, "{part:?}");
        }
    }
}
