//! Commands for charts on slides.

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
}
