//! Commands for charts on slides.

use super::LegendPlace;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideChartCommand {
    /// The gallery of kinds, for a new chart.
    Insert,
    /// The same for the selected chart.
    Kind,
    /// Opens or closes the small sheet with the chart's numbers.
    Numbers,
    /// Titles, axes, labels and series.
    Parts,
    /// Shows a part of the chart, or hides it.
    Show(SlideChartPart, bool),
    Legend(LegendPlace),
    /// One of the lines through the points.
    Trend(usize),
    /// Rows become the series, or columns again.
    SwitchRows,
    /// One of the looks.
    Style(usize),
    /// One of the sets of colors.
    Colors(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideChartPart {
    Title,
    AxisTitles,
    Labels,
    Table,
    Gridlines,
}

/// The selected chart, for its tab.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlideChartState {
    pub title: bool,
    pub axis_titles: bool,
    pub labels: bool,
    pub table: bool,
    pub gridlines: bool,
    pub legend: LegendPlace,
    /// It has axes: not a pie.
    pub axes: bool,
    /// Names of the lines through points, and the one it has. None are
    /// offered when it cannot have any.
    pub trends: Vec<&'static str>,
    pub trend: Option<usize>,
    pub styles: Vec<SlideChartStyle>,
    pub colors: Vec<SlideChartColors>,
}

/// How a look is shown in its gallery; colors are 0xRRGGBB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlideChartStyle {
    pub name: &'static str,
    pub paper: u32,
    pub ink: u32,
    pub accents: [u32; 3],
    pub lines: bool,
    pub labels: bool,
    pub hollow: bool,
    /// The space between two columns as a share of one.
    pub gap: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlideChartColors {
    pub name: &'static str,
    /// 0xRRGGBB
    pub colors: [u32; 5],
}
