//! Sparklines: small charts, each in one cell.

use super::CellRef;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum SparkKind {
    #[default]
    Line,
    Column,
    /// Only whether a value is above or below zero.
    WinLoss,
}

/// What an empty cell among the values is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum SparkBlanks {
    #[default]
    Gap,
    Zero,
    /// The line goes on to the next value.
    Joined,
}

/// Where an end of the vertical axis is.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum SparkEnd {
    /// At the outermost value of each sparkline.
    #[default]
    Own,
    /// At the outermost value of the whole group.
    Shared,
    At(f64),
}

/// The points that get a mark or a color of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct SparkMarks {
    pub high: bool,
    pub low: bool,
    pub first: bool,
    pub last: bool,
    pub negative: bool,
    /// All points of a line.
    pub all: bool,
}

/// Colors as 0xRRGGBB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SparkColors {
    pub series: u32,
    pub negative: u32,
    pub axis: u32,
    pub markers: u32,
    pub first: u32,
    pub last: u32,
    pub high: u32,
    pub low: u32,
}

impl SparkColors {
    /// One color for the series and one for every mark.
    pub fn new(series: u32, marks: u32) -> Self {
        SparkColors {
            series,
            negative: marks,
            axis: 0,
            markers: marks,
            first: marks,
            last: marks,
            high: marks,
            low: marks,
        }
    }
}

impl Default for SparkColors {
    /// The ones Excel starts with.
    fn default() -> Self {
        SparkColors::new(0x37_60_92, 0xD0_00_00)
    }
}

/// Sparklines that share their looks and may share an axis.
#[derive(Clone, Debug, PartialEq)]
pub struct SparkGroup {
    pub kind: SparkKind,
    pub sparks: Vec<Spark>,
    pub colors: SparkColors,
    pub marks: SparkMarks,
    /// Width of the line in points.
    pub weight: f64,
    pub blanks: SparkBlanks,
    /// Also values in hidden rows and columns.
    pub show_hidden: bool,
    /// The line at zero.
    pub axis: bool,
    pub right_to_left: bool,
    pub min: SparkEnd,
    pub max: SparkEnd,
    /// The cells with the dates of the values, which then stand as far
    /// apart as their dates.
    pub dates: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spark {
    pub at: CellRef,
    /// The cells it shows, such as `Sheet1!A1:F1`. Empty once they are gone.
    pub source: String,
}

pub const MAX_SPARK_WEIGHT: f64 = 1_584.0;

impl SparkGroup {
    pub fn new(kind: SparkKind, sparks: Vec<Spark>) -> Self {
        SparkGroup {
            kind,
            sparks,
            colors: SparkColors::default(),
            marks: SparkMarks {
                negative: kind == SparkKind::WinLoss,
                ..SparkMarks::default()
            },
            weight: 0.75,
            blanks: SparkBlanks::Gap,
            show_hidden: false,
            axis: false,
            right_to_left: false,
            min: SparkEnd::Own,
            max: SparkEnd::Own,
            dates: None,
        }
    }

    pub(crate) fn formulas_mut(&mut self) -> impl Iterator<Item = &mut String> {
        let sources = self.sparks.iter_mut().map(|s| &mut s.source);
        sources.chain(self.dates.as_mut())
    }
}

/// Each cell has one sparkline at most, and the numbers can be written.
pub fn sparks_fit(groups: &[SparkGroup]) -> bool {
    let mut seen = std::collections::HashSet::new();
    let end = |e: SparkEnd| !matches!(e, SparkEnd::At(v) if !v.is_finite());
    groups.iter().all(|g| {
        !g.sparks.is_empty()
            && (0.0..=MAX_SPARK_WEIGHT).contains(&g.weight)
            && end(g.min)
            && end(g.max)
            && g.sparks.iter().all(|s| {
                s.at.row < crate::sheet_ops::MAX_ROWS
                    && s.at.col < crate::sheet_ops::MAX_COLS
                    && seen.insert(s.at)
            })
    })
}
