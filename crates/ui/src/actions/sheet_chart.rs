//! Commands for the charts of a spreadsheet.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartCommand {
    /// Opens the gallery of charts at one of its groups; 0 has those that
    /// suit the selected cells. A chosen chart changes its kind.
    Kinds(usize),
    /// Opens the panel with everything about the chosen chart.
    Edit,
    /// Rows become the series, or columns again.
    SwitchRows,
    Title,
    Labels,
    Gridlines,
    Table,
    Legend(LegendPlace),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LegendPlace {
    #[default]
    None,
    Right,
    Left,
    Top,
    Bottom,
}

/// The chosen chart, for the ribbon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChartState {
    pub title: bool,
    pub legend: LegendPlace,
    pub labels: bool,
    pub gridlines: bool,
    pub table: bool,
    pub axes: bool,
}
