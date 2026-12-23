//! The Chart tab, while a chart of the slide is selected.

use gpui::{AnyElement, div, prelude::*, px};

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Group};
use super::slides_gallery::{PICTURE, Tile, frame, list, small_gallery};
use crate::actions::{
    LegendPlace, SlideChartCommand as D, SlideChartPart as P, SlideChartStyle, SlideCommand as C,
};
use crate::theme::rgb;

const PLACES: [(LegendPlace, &str); 5] = [
    (LegendPlace::None, "No legend"),
    (LegendPlace::Right, "On the right"),
    (LegendPlace::Left, "On the left"),
    (LegendPlace::Top, "Above"),
    (LegendPlace::Bottom, "Below"),
];

/// A small chart with columns.
fn small_chart(s: &SlideChartStyle) -> AnyElement {
    let (w, h) = PICTURE;
    let foot = h - 6.0;
    let line = |y: f32| {
        let line = div().absolute().left(px(5.)).top(px(y)).h(px(1.));
        line.w(px(w - 12.)).bg(rgb(s.ink)).opacity(0.35)
    };
    let step = (w - 14.0) / 3.0;
    let wide = step / (1.0 + s.gap);
    let bars = [12.0f32, 20.0, 16.0]
        .into_iter()
        .enumerate()
        .map(|(i, high)| {
            let color = rgb(s.accents[i]);
            div()
                .absolute()
                .left(px(6.0 + step * i as f32 + (step - wide) / 2.0))
                .top(px(foot - high))
                .w(px(wide))
                .h(px(high))
                .map(|d| match s.hollow {
                    true => d.border_1().border_color(color),
                    false => d.bg(color),
                })
        });
    let marks = [12.0f32, 20.0, 16.0]
        .into_iter()
        .enumerate()
        .map(|(i, high)| {
            div()
                .absolute()
                .left(px(4.0 + step * (i as f32 + 0.5)))
                .top(px(foot - high - 4.0))
                .w(px(5.))
                .h(px(2.))
                .bg(rgb(s.ink))
        });
    let lines = [foot, foot - 9.0, foot - 18.0];
    let lines = lines.into_iter().take(if s.lines { 3 } else { 1 });
    frame()
        .bg(rgb(s.paper))
        .children(lines.map(line))
        .children(bars)
        .when(s.labels, |d| d.children(marks))
        .into_any_element()
}

fn styles(shell: &Shell) -> Vec<Tile> {
    let all = shell.slide_ribbon.state.chart.styles.iter().enumerate();
    all.map(|(i, s)| {
        let look = *s;
        let mut t = Tile::new(s.name, move || small_chart(&look), C::Chart(D::Style(i)));
        t.help = "The paper, the lines and the labels; colors and words stay.";
        t
    })
    .collect()
}

fn colors(shell: &Shell) -> Choices {
    let all = shell.slide_ribbon.state.chart.colors.iter().enumerate();
    let tiles = all.map(|(i, c)| {
        let colors = c.colors;
        let look = move || {
            let one = |c: &u32| div().flex_1().h_full().bg(rgb(*c));
            let all = frame().flex().children(colors.iter().map(one));
            all.into_any_element()
        };
        Tile::new(c.name, look, C::Chart(D::Colors(i)))
    });
    list(tiles.collect())
}

fn trends(shell: &Shell) -> Choices {
    let s = &shell.slide_ribbon.state.chart;
    Choices::new(s.trends.iter().enumerate().map(|(i, name)| {
        Entry::new(*name)
            .on(s.trend == Some(i))
            .does(C::Chart(D::Trend(i)))
    }))
}

fn legends(shell: &Shell) -> Choices {
    let now = shell.slide_ribbon.state.chart.legend;
    Choices::new(PLACES.map(|(place, name)| {
        Entry::new(name)
            .on(now == place)
            .does(C::Chart(D::Legend(place)))
    }))
}

impl Shell {
    pub(super) fn slide_chart_groups(&self) -> Vec<Group> {
        let now = &self.slide_ribbon.state.chart;
        let part = |id, icon, name: &'static str, letters, part, on: bool| {
            Button::new(id, icon, name)
                .letters(letters)
                .on(on)
                .does(C::Chart(D::Show(part, !on)))
        };
        vec![
            Group::new("chart-type", "Type", "chart-column").item(
                Button::new("chart-kind", "chart-column", "Change Type")
                    .big()
                    .letters("C")
                    .help("Draw the same numbers as another kind of chart.")
                    .does(C::Chart(D::Kind)),
            ),
            Group::new("chart-data", "Data", "table")
                .item(
                    Button::new("chart-edit", "settings", "Edit Chart")
                        .big()
                        .letters("E")
                        .help("Titles, axes, colors, a second axis and the cells, beside the numbers.")
                        .does(C::Chart(D::Parts)),
                )
                .item(
                    Button::new("chart-numbers", "table", "Edit Data")
                        .big()
                        .letters("D")
                        .help("Show or hide the small sheet with the numbers of the chart.")
                        .does(C::Chart(D::Numbers)),
                )
                .item(
                    Button::new("chart-switch", "switch-rows", "Switch Rows and Columns")
                        .big()
                        .letters("J")
                        .help("Rows become the colored series, or columns again.")
                        .does(C::Chart(D::SwitchRows)),
                ),
            Group::new("chart-parts", "Show", "list-checks").items([
                part("chart-title", "type", "Title", "T", P::Title, now.title)
                    .help("A title above the chart."),
                part(
                    "chart-axis-titles",
                    "turn-text",
                    "Axis Titles",
                    "X",
                    P::AxisTitles,
                    now.axis_titles,
                )
                .help("What the numbers and the names along the edges are.")
                .enabled(now.axes),
                part("chart-labels", "tag", "Data Labels", "L", P::Labels, now.labels)
                    .help("The value beside every point."),
                part("chart-table", "table", "Data Table", "B", P::Table, now.table)
                    .help("The numbers in a table below the chart.")
                    .enabled(now.axes),
                part(
                    "chart-lines",
                    "gridlines",
                    "Gridlines",
                    "G",
                    P::Gridlines,
                    now.gridlines,
                )
                .help("Lines that help to read the values.")
                .enabled(now.axes),
                Button::new("chart-trend", "chart-line", "Trend Line")
                    .letters("R")
                    .help("A line that shows where the points go.")
                    .enabled(!now.trends.is_empty())
                    .on(now.trend.is_some_and(|t| t > 0))
                    .drop(|shell, _| trends(shell)),
                Button::new("chart-legend", "list", "Legend")
                    .letters("N")
                    .help("What each color stands for.")
                    .drop(|shell, _| legends(shell)),
            ]),
            small_gallery(
                Group::new("chart-look", "Style", "sparkles"),
                "chart-style",
                styles,
                Button::new("chart-styles", "sparkles", "Styles")
                    .letters("K")
                    .help("The paper, the lines and the labels of the whole chart."),
            )
            .item(
                Button::new("chart-colors", "paintbrush", "Colors")
                    .big()
                    .letters("O")
                    .help("Other colors of the theme for the series.")
                    .drop(|shell, _| colors(shell)),
            ),
            self.slide_arrange_group(),
            self.slide_size_group("chart-size", "Size"),
        ]
    }
}
