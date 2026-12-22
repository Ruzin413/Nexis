//! The Insert tab of a spreadsheet.

use gpui::{Context, Div, div, prelude::*};

use super::{Shell, big, group};
use crate::actions::{ChartChoice, SheetCommand};

impl Shell {
    pub(super) fn sheet_insert_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        bar.child(group("Charts", self.chart_buttons(cx)))
    }

    fn chart_buttons(&self, cx: &mut Context<Self>) -> Div {
        use ChartChoice as C;
        let kinds = [
            ("chart-new-column", "chart-column", "Column", C::Column),
            ("chart-new-bar", "chart-bar", "Bar", C::Bar),
            ("chart-new-line", "chart-line", "Line", C::Line),
            ("chart-new-pie", "chart-pie", "Pie", C::Pie),
            ("chart-new-scatter", "chart-scatter", "Scatter", C::Scatter),
        ];
        div()
            .flex()
            .gap_1()
            .children(kinds.map(|(id, icon, label, kind)| {
                let command = SheetCommand::InsertChart(kind);
                big(id, icon, label, Some(self.sheet_command(command, cx)))
            }))
    }
}
