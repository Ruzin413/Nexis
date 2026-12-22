//! The chart commands of the ribbon and the gallery of charts.

use ed_grid::{ChartPart, LegendPosition, SheetView, chart_groups};
use ed_ui::actions::{ChartCommand, ChartState, LegendPlace};
use ed_ui::dialog::{Dialog, Input, Row};
use gpui::{App, Context, Entity, Window};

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

/// Shows the gallery the sheet has ready.
pub(super) fn open_gallery(sheet: &Entity<SheetView>, window: &mut Window, cx: &mut App) {
    let Some((title, group)) = sheet.read(cx).chart_gallery() else {
        return;
    };
    let focus = cx.focus_handle();
    let (tiles, turned, taken, closed) =
        (sheet.clone(), sheet.clone(), sheet.clone(), sheet.clone());
    let at = focus.clone();
    let kinds = Input::own(move |_, _, cx| {
        let form = cx.entity().downgrade();
        let close = move |window: &mut Window, cx: &mut App| {
            form.update(cx, |form, cx| form.close(window, cx)).ok();
        };
        tiles.update(cx, |v, cx| v.chart_tiles(&at, close, cx))
    });
    Dialog::new(title)
        .width(880.)
        .rows([Row::wides([
            Input::list("group", chart_groups(), group, 312.).width(128.),
            kinds,
        ])])
        .on_change(move |form, _, _, cx| {
            let group = form.chosen("group").unwrap_or(0);
            turned.update(cx, |v, cx| v.show_chart_group(group, cx));
        })
        .on_cancel(move |_, _, cx| closed.update(cx, |v, cx| v.close_chart_gallery(cx)))
        .on_ok(move |_, _, cx| {
            let done = taken.update(cx, |v, cx| v.take_chart(cx));
            done.map_err(Into::into)
        })
        .open(window, cx);
    // The arrows choose a chart first; Tab goes to the list of kinds.
    window.focus(&focus, cx);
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
