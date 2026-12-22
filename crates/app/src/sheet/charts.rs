//! The chart commands of the ribbon.

use ed_grid::{ChartPart, LegendPosition, SheetView};
use ed_ui::actions::{ChartCommand, ChartState, LegendPlace};
use gpui::Context;

use super::SheetPane;

pub(super) fn run(pane: &mut SheetPane, command: ChartCommand, cx: &mut Context<SheetPane>) {
    pane.sheet.update(cx, |s, cx| match command {
        ChartCommand::Kinds(group) => s.open_charts(group, cx),
        ChartCommand::Edit => s.open_chart(cx),
        ChartCommand::SwitchRows => s.switch_chart_rows(cx),
        ChartCommand::Title => s.toggle_chart_part(ChartPart::Title, cx),
        ChartCommand::Labels => s.toggle_chart_part(ChartPart::Labels, cx),
        ChartCommand::Gridlines => s.toggle_chart_part(ChartPart::Gridlines, cx),
        ChartCommand::Table => s.toggle_chart_part(ChartPart::Table, cx),
        ChartCommand::Legend(place) => s.set_chart_legend(legend(place), cx),
    });
}

fn legend(place: LegendPlace) -> Option<LegendPosition> {
    Some(match place {
        LegendPlace::None => return None,
        LegendPlace::Right => LegendPosition::Right,
        LegendPlace::Left => LegendPosition::Left,
        LegendPlace::Top => LegendPosition::Top,
        LegendPlace::Bottom => LegendPosition::Bottom,
    })
}

pub(super) fn state(sheet: &SheetView) -> Option<ChartState> {
    let looks = sheet.chart_looks()?;
    Some(ChartState {
        title: looks.title,
        legend: match looks.legend {
            None => LegendPlace::None,
            Some(LegendPosition::Right | LegendPosition::TopRight) => LegendPlace::Right,
            Some(LegendPosition::Left) => LegendPlace::Left,
            Some(LegendPosition::Top) => LegendPlace::Top,
            Some(LegendPosition::Bottom) => LegendPlace::Bottom,
        },
        labels: looks.labels,
        gridlines: looks.gridlines,
        table: looks.table,
        axes: looks.axes,
    })
}
