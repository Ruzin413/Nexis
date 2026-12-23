//! What the Chart tab shows of the selected chart, and does with it.

use std::cell::RefCell;

use ed_model::slides::ChartPart;
use ed_slides::charts::{
    self, COLORS, Chart, ColorMod, LegendPosition, Part, STYLES, TREND_LINES, Theme, color_of,
};
use ed_ui::actions::{
    LegendPlace, SlideChartColors, SlideChartCommand, SlideChartPart, SlideChartState,
    SlideChartStyle,
};
use gpui::{Context, Window};

use super::SlidesView;
use super::chart::LOOK;

/// The state of the chart that was asked for last: reading one takes longer
/// than a frame should.
#[derive(Default)]
pub(super) struct Known(RefCell<Option<(ChartPart, Theme, SlideChartState)>>);

fn part(p: SlideChartPart) -> Part {
    match p {
        SlideChartPart::Title => Part::Title,
        SlideChartPart::AxisTitles => Part::AxisTitles,
        SlideChartPart::Labels => Part::Labels,
        SlideChartPart::Table => Part::Table,
        SlideChartPart::Gridlines => Part::Gridlines,
    }
}

fn place(p: LegendPlace) -> Option<LegendPosition> {
    match p {
        LegendPlace::None => None,
        LegendPlace::Right => Some(LegendPosition::Right),
        LegendPlace::Left => Some(LegendPosition::Left),
        LegendPlace::Top => Some(LegendPosition::Top),
        LegendPlace::Bottom => Some(LegendPosition::Bottom),
    }
}

fn state(c: &Chart, theme: &Theme) -> SlideChartState {
    let rgb = |c: charts::Color| c.0 >> 8;
    let shown = |c: &charts::ChartColor| rgb(c.resolve(theme));
    let styles = STYLES.iter().map(|s| {
        let accent = |i| shown(&color_of(0, i, 3));
        let mut ink = charts::ChartColor::theme(match s.dark {
            true => charts::ThemeSlot::Light1,
            false => charts::ThemeSlot::Dark1,
        });
        if !s.dark {
            ink.mods = vec![ColorMod::LumMod(0.65), ColorMod::LumOff(0.35)];
        }
        SlideChartStyle {
            name: s.name,
            paper: s.paper_color().map_or(rgb(theme.light1), |c| shown(&c)),
            ink: shown(&ink),
            accents: [accent(0), accent(1), accent(2)],
            lines: s.gridlines,
            labels: s.labels,
            hollow: s.hollow,
            gap: s.gap / 100.0,
        }
    });
    let colors = COLORS.iter().enumerate().map(|(set, (name, _))| {
        let one = |i| shown(&color_of(set, i, 5));
        SlideChartColors {
            name,
            colors: [one(0), one(1), one(2), one(3), one(4)],
        }
    });
    let trends = TREND_LINES.iter().map(|t| t.0);
    SlideChartState {
        title: c.shows(Part::Title),
        axis_titles: c.shows(Part::AxisTitles),
        labels: c.shows(Part::Labels),
        table: c.shows(Part::Table),
        gridlines: c.shows(Part::Gridlines),
        legend: match c.legend.as_ref().map(|l| l.position) {
            None => LegendPlace::None,
            Some(LegendPosition::Right | LegendPosition::TopRight) => LegendPlace::Right,
            Some(LegendPosition::Left) => LegendPlace::Left,
            Some(LegendPosition::Top) => LegendPlace::Top,
            Some(LegendPosition::Bottom) => LegendPlace::Bottom,
        },
        axes: c.has_axes(),
        trends: trends.filter(|_| c.takes_trends()).collect(),
        trend: c.trend_line(),
        styles: styles.collect(),
        colors: colors.collect(),
    }
}

impl SlidesView {
    pub(super) fn chart_state(&self) -> SlideChartState {
        let chart = self.editor.selected_chart().and_then(|s| s.chart.as_ref());
        let Some(chart) = chart else {
            return SlideChartState::default();
        };
        let theme = self.editor.chart_theme();
        let mut known = self.chart_known.0.borrow_mut();
        if let Some((of, with, state)) = &*known
            && std::sync::Arc::ptr_eq(&of.0, &chart.0)
            && *with == theme
        {
            return state.clone();
        }
        let new = charts::read(&chart.0).map_or_else(|_| Default::default(), |c| state(&c, &theme));
        *known = Some((chart.clone(), theme, new.clone()));
        new
    }

    /// The commands that change the selected chart at once.
    pub(super) fn chart_look(
        &mut self,
        command: SlideChartCommand,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut problem = None;
        let change = |c: &mut Chart| match command {
            SlideChartCommand::Show(p, on) => c.show(part(p), on, &LOOK),
            SlideChartCommand::Legend(p) => c.set_legend(place(p), &LOOK),
            SlideChartCommand::Trend(i) => c.set_trend_line(i),
            SlideChartCommand::Style(i) => c.set_style(i, &LOOK),
            SlideChartCommand::Colors(i) => c.set_colors(i),
            SlideChartCommand::SwitchRows => problem = c.switch_rows().err(),
            SlideChartCommand::Insert
            | SlideChartCommand::Kind
            | SlideChartCommand::Numbers
            | SlideChartCommand::Parts => {}
        };
        self.change_chart(change, w, cx);
        self.charts.problem = problem;
    }
}
